//! Scope arguments, per-scope factories, and forwarding through the root provider.
use super::imports::{GenUnifiedScopeImportsInput, gen_unified_scope_imports};
use super::{
    LazyEntry, ProvideEntry, ProvideScope, entries_use_self, gen_methods, gen_sources, owner,
    provide_entries_on_fields, provide_entries_on_struct, replace_self,
};
use crate::core::{
    Factory, FieldFactoryExpr, RequestBounds, TypedFactory, collection::group_by,
    ensure_path_only_attr, error, fresh_ident, inject_impl, input_request, request_value,
    uses_params, written_request,
};
use crate::factory;
use crate::injectable::factory_body;
use crate::lazy::LazyField;
use crate::partial::{PartialInput, SourceField, gen_partial};
use proc_macro2::Span;
use quote::{ToTokens, format_ident, quote};
use syn::{
    Field, GenericParam, Ident, Lifetime, LifetimeParam, Token, Type,
    ext::IdentExt,
    parse::{Parse, ParseStream, Parser},
    punctuated::Punctuated,
    spanned::Spanned,
};

/// Whether `ty` is covariant in the lifetime param `lifetime`, as far as its syntax tells: it
/// doesn't name it, or names it only as the lifetime of references, through shared references,
/// `*const` pointers, tuples, arrays and slices. Another type naming it (ex: `Cell<&'scope T>`, or
/// `Foo<'scope>`, whose variance the macro can't see) may not be covariant in it.
fn covariant_in(ty: &Type, lifetime: &[&GenericParam]) -> bool {
    if !uses_params(lifetime, ty) {
        return true;
    }
    match ty {
        Type::Reference(r) if r.mutability.is_none() => covariant_in(&r.elem, lifetime),
        Type::Reference(r) => !uses_params(lifetime, &r.elem),
        Type::Ptr(p) => match p.mutability {
            syn::PointerMutability::Const(_) => covariant_in(&p.elem, lifetime),
            syn::PointerMutability::Mut(_) => !uses_params(lifetime, &p.elem),
        },
        Type::Tuple(t) => t.elems.iter().all(|e| covariant_in(e, lifetime)),
        Type::Array(a) => covariant_in(&a.elem, lifetime),
        Type::Slice(s) => covariant_in(&s.elem, lifetime),
        Type::Paren(p) => covariant_in(&p.elem, lifetime),
        Type::Group(g) => covariant_in(&g.elem, lifetime),
        _ => false,
    }
}

pub(super) struct ScopeInput<'a> {
    pub(super) visibility: &'a syn::Visibility,
    pub(super) ident: &'a Ident,
    pub(super) generic_params: &'a [&'a GenericParam],
    pub(super) generic_keys: &'a [proc_macro2::TokenStream],
    pub(super) where_predicates: &'a proc_macro2::TokenStream,
    pub(super) fields: &'a [&'a Field],
    pub(super) import_attr_indexes: &'a [usize],
    pub(super) provide_attrs: &'a [Vec<&'a syn::Attribute>],
    pub(super) lazy_fields: &'a [Option<LazyField>],
    pub(super) provide_input_attr: &'a [TypedFactory],
    pub(super) scope_input_attr: &'a [&'a syn::Attribute],
    /// The provider's own subscribers (`#[subscribe]`), which its scopes run too.
    pub(super) subscriptions: &'a [syn::Path],
}

pub(super) fn gen_scope_output(
    ScopeInput {
        visibility,
        ident,
        generic_params,
        generic_keys,
        where_predicates,
        fields,
        import_attr_indexes,
        provide_attrs,
        lazy_fields,
        provide_input_attr,
        scope_input_attr,
        subscriptions,
    }: ScopeInput<'_>,
) -> syn::Result<proc_macro2::TokenStream> {
    if scope_input_attr.is_empty() {
        return Ok(proc_macro2::TokenStream::new());
    }
    for param in generic_params {
        if let GenericParam::Lifetime(lt) = param
            && lt.lifetime.ident == "scope"
        {
            return Err(syn::Error::new(
                lt.lifetime.span(),
                "lifetime name `'scope` is reserved for `#[scope]` on this provider",
            ));
        }
    }
    let scope_lifetime = &GenericParam::Lifetime(LifetimeParam {
        lifetime: Lifetime::new("'scope", Span::call_site()),
        attrs: vec![],
        colon_token: None,
        bounds: Punctuated::default(),
    });
    let mut scope_generic_params = vec![scope_lifetime];
    scope_generic_params.extend_from_slice(generic_params);
    let mut scope_generic_keys = vec![quote! {'scope}];
    scope_generic_keys.extend_from_slice(generic_keys);

    // Errors that the scope is generated without, as for an invalid `#[provide]` (see
    // `provide_errors`): a `#[subscribe]`, left out, and an `#[import]` or `#[arg]` with args,
    // taken without them. The scope's uses then add no misleading errors.
    let mut reported = Vec::new();
    let mut scope_fields = Vec::new();
    for attr in scope_input_attr {
        let subscribed = attr
            .parse_args()
            .ok()
            .map(without_subscribes)
            .filter(|(_, subscribes)| !subscribes.is_empty());
        let field = match subscribed {
            // Parsed without its `#[subscribe]`s, if it has more.
            Some((tokens, subscribes)) => {
                reported.extend(subscribes);
                if tokens.is_empty() {
                    continue;
                }
                parse_scope_field.parse2(tokens)
            }
            None => attr.parse_args_with(parse_scope_field),
        };
        let field = field.map_err(|e| {
            error::combine(
                syn::Error::new(attr.span(), "Unable to parse scope field."),
                e,
            )
        })?;
        scope_fields.push(field);
    }
    for field in &mut scope_fields {
        for attr in &mut field.attrs {
            for name in ["import", "arg"] {
                if attr.path().is_ident(name)
                    && let Err(e) = ensure_path_only_attr(attr, name)
                {
                    reported.push(e);
                    attr.meta = syn::Meta::Path(attr.path().clone());
                }
            }
        }
    }
    let scope_fields = scope_fields;
    // The `#[provide]`s of the scope fields are generated with the provider's. An invalid one is
    // reported and skipped: the provider and its scopes are still generated, so their uses don't
    // add misleading errors.
    let provide_errors = scope_fields
        .iter()
        .flat_map(|f| &f.attrs)
        .filter(|a| a.path().is_ident("provide") && !matches!(a.meta, syn::Meta::Path(_)))
        .filter_map(|a| crate::core::validate_attrs::<FieldFactoryExpr>([a], "provide").err())
        .map(|e| e.to_compile_error())
        .collect::<Vec<_>>();
    let is_valid_provide = |a: &syn::Attribute| {
        a.path().is_ident("provide")
            && (matches!(a.meta, syn::Meta::Path(_)) || a.parse_args::<FieldFactoryExpr>().is_ok())
    };
    let grouped_fields = group_by(scope_fields.iter(), |k| {
        k.ident.as_ref().map(|i| i.unraw().to_string())
    });
    let scope_outputs = grouped_fields.iter().map(|(scope_name, scope_fields)| -> syn::Result<_> {
        let scope_ident = match scope_name {
            Some(n) => format_ident!("{}{}Scope", ident, snake_to_pascal(n)),
            None => format_ident!("{ident}Scope"),
        };
        let scope_fn_ident = match scope_name {
            Some(n) => format_ident!("{n}_scope"),
            None => format_ident!("scope"),
        };
        let arg_scope_fields =  scope_fields.iter()
            .map(|f| f.attrs.iter().rfind(|a| match &a.meta {
                syn::Meta::Path(p) => p.is_ident("arg"),
                _ => false,
            }).is_some()).collect::<Vec<_>>();
        let scope_lazy_fields = crate::lazy::lazy_fields(scope_fields, &[])?;
        // A field's factory (`#[inject(...)]`), as on the fields of a struct: the last one. An arg
        // is given to the scope method. A `#[lazy]` field starts empty.
        let factories = scope_fields.iter().zip(&arg_scope_fields).enumerate()
            .map(|(i, (f, arg))| {
                if scope_lazy_fields[i].is_some() {
                    return Ok(Some(crate::lazy::uninit()));
                }
                let mut last = None;
                for attr in f.attrs.iter().filter(|a| a.path().is_ident("inject")) {
                    if *arg {
                        return Err(syn::Error::new(
                            attr.span(),
                            "an `#[arg]` scope field is given to the scope method: it can't have `#[inject]`",
                        ));
                    }
                    let parsed = attr.parse_args::<Factory>().map_err(|e| {
                        error::combine(syn::Error::new(attr.span(), "Unable to parse inject attribute"), e)
                    })?;
                    parsed.reject_previous()?;
                    last = Some(parsed);
                }
                Ok(last)
            })
            .collect::<syn::Result<Vec<_>>>()?;
        // The scope's imports and provides are generated below.
        let scope_field_outputs = scope_fields.iter().map(|f| {
            let mut f = f.to_owned().to_owned();
            f.ident = None;
            f.attrs.retain(|a| !a.path().is_ident("import") && !a.path().is_ident("provide"));
            quote! { #f }
        });
        let root_path = syn::Index::from(scope_fields.len());
        let fields_path_prefix = quote!{#root_path.};
        // Identify scope fields that have #[import]
        let scope_import_field_indexes: Vec<usize> = scope_fields.iter()
            .enumerate()
            .filter(|(_, f)| f.attrs.iter().any(|a| a.path().is_ident("import")))
            .map(|(i, _)| i)
            .collect();
        // Generate unified imports: combines root's imports + scope's own imports.
        let (import_outputs, modules) = gen_unified_scope_imports(GenUnifiedScopeImportsInput {
            root_ident: ident,
            scope_ident: &scope_ident,
            scope_generic_params: &scope_generic_params,
            scope_generic_keys: &scope_generic_keys,
            where_predicates,
            root_path: &root_path,
            root_fields: fields,
            root_import_attr_indexes: import_attr_indexes,
            scope_fields,
            scope_import_field_indexes: &scope_import_field_indexes,
            subscriptions,
        })?;
        let provide_scope = ProvideScope {
            root_path: &root_path,
            provider_type: match generic_keys {
                [] => quote! { #ident },
                keys => quote! { #ident::<#(#keys),*> },
            },
        };
        // The provider's `#[provide]`s in the order they are written, as in the provider. Its
        // `#[lazy]` values are its own, cached in its fields: given by it, numbered as there.
        let mut provide_entries = provide_entries_on_struct(provide_input_attr, Some(&provide_scope));
        let first_number = import_attr_indexes.len() + provide_input_attr.len() + 1;
        provide_entries.extend(
            provide_entries_on_fields(&fields_path_prefix, fields, provide_attrs, lazy_fields)
                .into_iter()
                .enumerate()
                .map(|(k, entry)| match entry.lazy {
                    Some(_) => ProvideEntry {
                        ty: replace_self(entry.ty, &provide_scope.provider_type, None),
                        body: quote! {},
                        inputs: Vec::new(),
                        lazy: Some(LazyEntry::Root {
                            provider_type: quote! { #ident<#(#generic_keys),*> },
                            number: first_number + k,
                            path: root_path.clone(),
                        }),
                    },
                    None => entry,
                }),
        );
        // The scope's own fields, after its provider's `#[provide]`s: they win. Imported modules
        // are not implicitly provided, matching root providers (and avoiding conflicts with
        // `#[export(&'prov Self, ...)]`). Other fields give their reference, and what their own
        // `#[provide]`s give. A bare `#[provide]` gives the reference, rather than giving it
        // twice.
        let scope_fields_without_names = scope_fields.iter().map(|f| Field { ident: None, ..(*f).clone() }).collect::<Vec<_>>();
        let scope_fields_without_names = scope_fields_without_names.iter().collect::<Vec<_>>();
        let provide_attr: syn::Attribute = syn::parse_quote! { #[provide] };
        // A `#[lazy]` field gives its `&T`, rather than a reference to its cache.
        let scope_provide_attrs = scope_fields_without_names.iter().enumerate()
            .map(|(i, f)| {
                let provides = f.attrs.iter().filter(|a| is_valid_provide(a)).collect::<Vec<_>>();
                let is_import = f.attrs.iter().any(|a| a.path().is_ident("import"));
                let has_lazy = scope_lazy_fields[i].is_some();
                let has_bare_provide = provides.iter().any(|a| matches!(a.meta, syn::Meta::Path(_)));
                let implicit = (!is_import && !has_lazy && !has_bare_provide).then_some(&provide_attr);
                implicit.into_iter().chain(provides).collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        provide_entries.extend(provide_entries_on_fields(
            &quote! {},
            &scope_fields_without_names,
            &scope_provide_attrs,
            &scope_lazy_fields,
        ));
        let scope_type = quote! { #scope_ident<#(#scope_generic_keys),*> };
        let provide_outputs = gen_sources(&scope_ident, &scope_generic_params, &scope_type, where_predicates, &modules, &provide_entries);
        // Its dependencies can use the scope (ex: to resolve values later), as an injectable
        // rather than a source: its type uses the provider's generic params, which would require
        // bounds for every selection in generic code. A provider's `#[provide(&'prov Self, self)]`
        // gives the provider's reference instead, in the scope too.
        let out = fresh_ident(format_ident!("nject_out"), &quote! { #scope_type #where_predicates });
        let short = Lifetime::new(&format!("'{out}"), out.span());
        // The scope, and the temporary providers creating the fields of a struct it creates, give
        // it, with its lifetime shortened to the borrow: under a bound for every borrow, an elided
        // `&Scope` is `&'l Scope<'l>`. Only a scope whose fields are covariant in `'scope` (see
        // `covariant_in`) can be shortened. Otherwise forward its exact type through
        // the same InScope impls on views, nested contexts and temporary providers.
        let scope_lifetime_param = scope_generic_params.iter().copied()
            .filter(|p| matches!(p, GenericParam::Lifetime(l) if l.lifetime.ident == "scope"))
            .collect::<Vec<_>>();
        let covariant = scope_fields.iter().all(|f| covariant_in(&f.ty, &scope_lifetime_param));
        let in_scope = fresh_ident(format_ident!("NjectInScope"), &quote! { #scope_type #where_predicates });
        let (injected_scope, injection_params) = if covariant {
            (quote!(#scope_ident<'prov, #(#generic_keys),*>), generic_params)
        } else {
            (scope_type.clone(), scope_generic_params.as_slice())
        };
        let outlives = (!covariant).then(|| quote!(#injected_scope: 'prov,));
        let injection = inject_impl(
            &quote! { #scope_type #where_predicates #in_scope },
            quote! { 'prov, #short, #(#injection_params,)* #in_scope },
            &in_scope.to_token_stream(),
            &quote! { &#short #injected_scope },
            quote! { 'prov: #short, #outlives #in_scope: ::nject::__private::InScope<'prov, #injected_scope>, #where_predicates },
            quote! { provider.scope() },
        );
        let self_injectable = quote! {
            #[doc(hidden)]
            impl<'prov, #(#scope_generic_params),*> ::nject::__private::InScope<'prov, #injected_scope> for #scope_type
                where #where_predicates
            {
                #[inline]
                fn scope(&'prov self) -> &'prov #injected_scope {
                    self
                }
            }
            #[doc(hidden)]
            #injection
        };
        let scope_methods = gen_methods(&scope_ident, &scope_generic_params, &scope_generic_keys, where_predicates);
        // Its provider owns the modules it imports, the scope its own (see
        // `nject::__private::OwnerOf`).
        let owner_output = (!modules.is_empty()).then(|| {
            let root = quote! { #ident<#(#generic_keys),*> };
            let names = quote! { #root #scope_type #(#scope_generic_params)* #where_predicates };
            let limit = fresh_ident(format_ident!("NJECT_LIMIT"), &names);
            let (own, own_value) = owner(entries_use_self(&provide_entries), &limit);
            let impl_owner = |module: proc_macro2::TokenStream, owner: proc_macro2::TokenStream, predicates: proc_macro2::TokenStream, value: proc_macro2::TokenStream| quote! {
                #[doc(hidden)]
                impl<'prov, #(#scope_generic_params,)* const #limit: usize> ::nject::__private::OwnerOf<'prov, #module, #limit> for #scope_type
                    where #predicates #where_predicates
                {
                    type Owner = #owner;

                    #[inline(always)]
                    fn owner(&'prov self) -> &'prov Self::Owner {
                        #value
                    }
                }
            };
            let root_count = import_attr_indexes.len();
            let owners = (1..=modules.len()).map(|index| {
                let slot = quote! { ::nject::__private::Number<#index> };
                if index <= root_count {
                    let root_owner = quote! { ::nject::__private::OwnerOf<'prov, #slot> };
                    impl_owner(slot, quote! { <#root as #root_owner>::Owner }, quote! { #root: #root_owner, },
                               quote! { <#root as #root_owner>::owner(self.#root_path) })
                } else {
                    impl_owner(slot, own.clone(), quote! {}, own_value.clone())
                }
            });
            quote! { #(#owners)* }
        });
        // The scope's fields are its sources: each field after the first gets the fields before it
        // (see `crate::partial`), unless it is an arg.
        let sources = scope_fields_without_names.iter().zip(&scope_provide_attrs).enumerate()
            .map(|(index, (field, provides))| {
                let exports = field.attrs.iter().any(|a| a.path().is_ident("import"));
                let values = provides.iter().map(|a| FieldFactoryExpr::of(a)).collect();
                SourceField { index, field, exports, values }
            })
            .collect::<Vec<_>>();
        let layered = (0..scope_fields.len())
            .map(|i| i > 0 && !arg_scope_fields[i])
            .collect::<Vec<_>>();
        let partial = layered.contains(&true).then(|| gen_partial(PartialInput {
            owner: &scope_ident,
            vis: visibility,
            generic_params: &scope_generic_params,
            generic_keys: &scope_generic_keys,
            where_predicates,
            sources: &sources,
            // The provider's own `#[provide]`s are its sources, which the scope's fields get.
            struct_values: &[],
        }));
        let borrow = Lifetime::new(&format!("'{}", fresh_ident(format_ident!("nject_l"), &quote! { #scope_type #where_predicates })), Span::call_site());
        let local = |i: usize| Ident::new(&format!("__nject_field_{i}"), Span::mixed_site());
        let scope_field_provides = scope_fields.iter()
            .enumerate()
            .map(|(i, _)| match (arg_scope_fields[i], &partial) {
                (true, _) => {
                    let ident = format_ident!("v{i}");
                    quote!{#ident}
                },
                (false, Some(partial)) if layered[i] => {
                    let partial_ty = partial.ty(&quote! { '_ }, &quote! { '_ }, &quote! { Self }, i);
                    let partial = partial.value(&quote! { Self }, &quote! { self }, i);
                    let value = match &factories[i] {
                        Some(factory) => factory_body(&scope_generic_params, factory, true, &partial_ty),
                        None => request_value(&written_request(scope_fields[i].ty.to_token_stream()), &quote! { provider }, &partial_ty),
                    };
                    quote! {
                        {
                            let provider = &#partial;
                            #value
                        }
                    }
                },
                (false, _) => match &factories[i] {
                    Some(factory) => {
                        let value = factory_body(&scope_generic_params, factory, false, &quote! { Self });
                        quote! {
                            {
                                let provider = self;
                                #value
                            }
                        }
                    }
                    None => quote!{self.provide()},
                },
            })
            .collect::<Vec<_>>();
        // The provider's `Provider` impl compares types: in this generic impl, it can't when the
        // provider's exports or `#[provide]`s use its generic params. The caller, with concrete
        // types, checks it.
        let field_types = scope_fields.iter().map(|f| &f.ty);
        let names = quote! { #scope_type #where_predicates #(#generic_params)* #(#field_types)* };
        // A field is requested, or the inputs of its factory: as written from the temporary
        // provider creating it, else as functions of the borrow from the provider.
        let mut field_bounds = RequestBounds::new(&names);
        let scope_fn_bounds = scope_fields.iter()
            .enumerate()
            .filter(|(i, _)| !arg_scope_fields[*i])
            .filter_map(|(i, f)| {
                let ty = &f.ty;
                let arguments = factories[i].iter().flat_map(|f| &f.inputs);
                let collections = arguments.clone().filter_map(factory::all);
                let inputs = arguments.filter(|a| factory::all(a).is_none()).map(|input| &input.ty);
                match &partial {
                    Some(partial) if layered[i] => {
                        let partial_ty = partial.ty(&borrow.to_token_stream(), &quote! { 'scope }, &quote! { Self }, i);
                        for f in collections {
                            if factory::borrows_outer(&f, &scope_generic_params) {
                                field_bounds.iterate(&quote!(Self), &f, &quote!('scope));
                            } else {
                                field_bounds.iterate_higher_ranked(&partial_ty, &f, &borrow);
                            }
                        }
                        let requests = match &factories[i] {
                            Some(_) => inputs.map(|ty| written_request(ty.to_token_stream())).collect(),
                            None => vec![written_request(ty.to_token_stream())],
                        };
                        for request in &requests {
                            field_bounds.add_higher_ranked(&partial_ty, request, &borrow);
                        }
                        None
                    }
                    _ if factories[i].is_some() => {
                        for f in collections {
                            field_bounds.iterate(&quote!(Self), &f, &quote!('scope));
                        }
                        for ty in inputs {
                            field_bounds.add(&quote! { Self }, &input_request(ty.to_token_stream()), &quote! { 'scope });
                        }
                        None
                    }
                    _ => Some(quote! { Self: ::nject::Provider<'scope, #ty>, }),
                }
            })
            .collect::<Vec<_>>();
        let (scope_fn_keys, field_bounds) = (field_bounds.params(), field_bounds.predicates());
        let scope_construction = match &partial {
            None => quote! { #scope_ident(#(#scope_field_provides,)* self) },
            // Each field in a local, so that the fields after it can borrow it from the slots,
            // until the last field created by the temporary provider.
            Some(partial) => {
                let last_layered = layered.iter().rposition(|l| *l).unwrap_or_default();
                let locals = (0..scope_fields.len()).map(local).collect::<Vec<_>>();
                let fills = locals.iter().enumerate()
                    .map(|(i, local)| (i < last_layered).then(|| partial.fill(i, local)));
                let slots = partial.slots();
                quote! {
                    #slots
                    #(let #locals = #scope_field_provides; #fills)*
                    #scope_ident(#(#locals,)* self)
                }
            }
        };
        let partial_output = partial.as_ref().map(|p| &p.output);
        let scope_args = scope_fields.iter()
            .enumerate()
            .filter_map(|(i, f)| match arg_scope_fields[i] {
                true => {
                    let ident = format_ident!("v{i}");
                    let ty = &f.ty;
                    Some(quote!{#ident: #ty})
                },
                false => None
            });

        let scope_fn_doc = format!("Creates a `{scope_ident}`, providing the scoped dependencies.");
        let scope_struct_doc = format!("Scope of `{ident}`, created with `{ident}::{scope_fn_ident}`. Provides itself, and derefs to its `{ident}`.");
        Ok(quote!{

            impl<#(#generic_params),*> #ident<#(#generic_keys),*>
                where #where_predicates
            {
                #[doc = #scope_fn_doc]
                #[inline]
                pub fn #scope_fn_ident<'scope, #scope_fn_keys>(&'scope self, #(#scope_args),*) -> #scope_ident<#(#scope_generic_keys),*>
                    where #(#scope_fn_bounds)* #field_bounds
                {
                    #scope_construction
                }
            }

            #partial_output

            #[doc = #scope_struct_doc]
            #[::nject::injectable]
            #[derive(::nject::__private::ScopeHelperAttr)]
            #visibility struct #scope_ident<'scope, #(#generic_params),*>(#(#scope_field_outputs,)* &'scope #ident<#(#generic_keys),*>)
                where #where_predicates;

            // The provider's `#[provide]` attributes use `self` as the provider: in the scope,
            // `self` is the scope, which gets the provider's methods and converts to it.
            impl<#(#scope_generic_params),*> ::core::ops::Deref for #scope_ident<#(#scope_generic_keys),*>
                where #where_predicates
            {
                type Target = #ident<#(#generic_keys),*>;

                #[inline]
                fn deref(&self) -> &Self::Target {
                    self.#root_path
                }
            }

            #scope_methods
            #(#import_outputs)*
            #provide_outputs
            #owner_output
            #self_injectable
        })
    }).collect::<syn::Result<Vec<_>>>()?;
    let reported = reported.iter().map(syn::Error::to_compile_error);
    Ok(quote! {#(#scope_outputs)* #(#provide_errors)* #(#reported)*})
}

// Converts a snake case string to a pascal case string
fn snake_to_pascal(snake: &str) -> String {
    let words = snake.split('_');
    words
        .map(|word| {
            let mut chars = word.chars();
            let first = chars.next();
            match first {
                Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

/// The tokens of a `#[scope(..)]` without its `#[subscribe]`s, alone or on its field, and an error
/// for each: a scope has no subscribers of its own.
fn without_subscribes(
    tokens: proc_macro2::TokenStream,
) -> (proc_macro2::TokenStream, Vec<syn::Error>) {
    use proc_macro2::{Delimiter, TokenTree};
    let (mut kept, mut errors) = (Vec::new(), Vec::new());
    let mut tokens = tokens.into_iter().peekable();
    while let Some(token) = tokens.next() {
        let subscribe = match (&token, tokens.peek()) {
            (TokenTree::Punct(pound), Some(TokenTree::Group(group))) => {
                pound.as_char() == '#'
                    && group.delimiter() == Delimiter::Bracket
                    && matches!(group.stream().into_iter().next(),
                        Some(TokenTree::Ident(i)) if i == "subscribe")
            }
            _ => false,
        };
        if !subscribe {
            kept.push(token);
            continue;
        }
        let group = tokens.next();
        errors.push(syn::Error::new_spanned(
            quote! { #token #group },
            "a scope has no subscribers of its own: it runs those of its provider and of its imports. List them with `#[subscribe(..)]` on the provider, or on a module that the scope imports (`#[scope(#[import] Module)]`)",
        ));
    }
    (kept.into_iter().collect(), errors)
}

fn parse_scope_field(input: ParseStream) -> syn::Result<Field> {
    if input.peek(Ident) && input.peek2(Token![:]) {
        let ident = Ident::parse(input)?;
        let _token: Token![:] = input.parse()?;
        let mut field = Field::parse_unnamed(input)?;
        field.ident = Some(ident);
        Ok(field)
    } else {
        Field::parse_unnamed(input)
    }
}
