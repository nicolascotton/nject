use crate::core::{
    DeriveInput, Factory, FieldFactoryExpr, RequestBounds, TypedFactory, borrow_fn,
    collection::group_by, elide_to_prov, ensure_path_only_attr, error, fresh_ident, inject_impl,
    input_request, is_long_ref, member, request_bound, request_value, shorten_shared_ref,
    shorten_shared_ref_to_borrow, type_key::import_key, uses_params, with_lint_attrs,
    written_request,
};
use crate::injectable::factory_body;
use crate::lazy::LazyField;
use crate::partial::{PartialInput, SourceField, gen_partial};
use proc_macro2::{Delimiter, Group, Spacing, Span, TokenTree};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::{
    Field, GenericParam, Ident, Lifetime, LifetimeParam, Member, Token, Type,
    ext::IdentExt,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
    spanned::Spanned,
};

pub(crate) fn handle_provider(input: &DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    input.ensure_struct("provider", None)?;
    crate::lazy::ensure_on_fields(&input.attrs)?;
    let ident = &input.ident;
    let fields = input.fields().iter().collect::<Vec<_>>();
    let generic_keys = input.generic_keys();
    let generic_params = input.generic_params();
    let where_predicates = input.where_predicates();
    let import_attr_indexes = fields
        .iter()
        .enumerate()
        .filter_map(|(i, f)| {
            let mut found = false;
            for attr in f.attrs.iter().filter(|a| a.path().is_ident("import")) {
                if let Err(e) = ensure_path_only_attr(attr, "import") {
                    return Some(Err(e));
                }
                found = true;
            }
            found.then_some(Ok(i))
        })
        .collect::<syn::Result<Vec<_>>>()?;
    let provide_attrs = fields
        .iter()
        .map(|f| {
            f.attrs
                .iter()
                .filter(|a| a.path().is_ident("provide"))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let lazy_fields = crate::lazy::lazy_fields(&fields, &input.attrs)?;
    let provide_input_attr = input
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("provide"))
        .collect::<Vec<_>>();
    let scope_attr = input
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("scope"))
        .collect::<Vec<_>>();
    crate::core::validate_attrs::<FieldFactoryExpr>(
        provide_attrs
            .iter()
            .flatten()
            .copied()
            .filter(|a| !matches!(a.meta, syn::Meta::Path(_))),
        "provide",
    )?;
    crate::core::validate_attrs::<TypedFactory>(provide_input_attr.iter().copied(), "provide")?;

    ensure_unique_imports(import_attr_indexes.iter().map(|i| &fields[*i].ty))?;

    // In the order they are written, the last one winning: on the struct, then on the fields.
    let mut provide_entries = provide_entries_on_struct(&provide_input_attr, None);
    provide_entries.extend(provide_entries_on_fields(
        &quote! {},
        &fields,
        &provide_attrs,
        &lazy_fields,
    ));
    let (import_outputs, modules) = gen_imports_for_import_attr(
        ident,
        &generic_params,
        &generic_keys,
        &where_predicates,
        &fields,
        &import_attr_indexes,
    )?;
    let distinct_check = distinct_imports_check(&modules, &[]);
    let sources_output = gen_sources(
        ident,
        &generic_params,
        &quote! { #ident<#(#generic_keys),*> },
        &where_predicates,
        &modules,
        &provide_entries,
    );
    let scope_output = gen_scope_output(GenScopeOuptutInput {
        visibility: &input.vis,
        ident,
        generic_params: &generic_params,
        generic_keys: &generic_keys,
        where_predicates: &where_predicates,
        fields: &fields,
        import_attr_indexes: &import_attr_indexes,
        provide_attrs: &provide_attrs,
        lazy_fields: &lazy_fields,
        provide_input_attr: &provide_input_attr,
        scope_input_attr: &scope_attr,
    })?;

    // The provider's impl of `Provider` for every type comes with its sources.
    let core_output = gen_methods(ident, &generic_params, &generic_keys, &where_predicates);
    // It owns the modules it imports, also in its scopes (see `nject::__private::OwnerOf`).
    let names = input.to_token_stream();
    let module = fresh_ident(format_ident!("NjectModule"), &names);
    let scope_imports = scope_attr.iter().any(|a| {
        a.parse_args_with(parse_scope_field)
            .is_ok_and(|f| f.attrs.iter().any(|a| a.path().is_ident("import")))
    });
    let imports_output = (!modules.is_empty() && scope_imports).then(|| {
        let tree = crate::module::export_tree(
            &modules
                .iter()
                .enumerate()
                .map(|(n, m)| {
                    let (ty, number) = (&m.ty, proc_macro2::Literal::usize_unsuffixed(n + 1));
                    quote! { ::nject::__private::ModuleLeaf<#ty, #number> }
                })
                .collect::<Vec<_>>(),
        );
        quote! {
            #[doc(hidden)]
            impl<#(#generic_params,)* #module> ::nject::__private::ImportsModule<#module> for #ident<#(#generic_keys),*>
                where #tree: ::nject::__private::ExportTree<#module, ::nject::__private::Modules>, #where_predicates
            {
                const IMPORTS: bool = <#tree as ::nject::__private::ExportTree<#module, ::nject::__private::Modules>>::LAST != 0;
            }
        }
    });
    let owner_output = (!modules.is_empty()).then(|| {
        let limit = fresh_ident(format_ident!("NJECT_LIMIT"), &names);
        let (owner, value) = owner(entries_use_self(&provide_entries), &limit);
        quote! {
            #[doc(hidden)]
            impl<'prov, #(#generic_params,)* #module, const #limit: usize> ::nject::__private::OwnerOf<'prov, #module, #limit> for #ident<#(#generic_keys),*>
                where #where_predicates
            {
                type Owner = #owner;

                #[inline(always)]
                fn owner(&'prov self) -> &'prov #owner {
                    #value
                }
            }
        }
    });
    Ok(with_lint_attrs(
        input,
        quote! {
            #core_output
            #(#import_outputs)*
            #distinct_check
            #sources_output
            #owner_output
            #imports_output
            #scope_output
        },
    ))
}

/// What a provider gets whatever its attributes: the values of injectable types and its
/// `provide` and `iter` methods. Generated when its attributes are invalid, so that its uses don't
/// add misleading errors (ex: no method named `provide`).
pub(crate) fn gen_provider_core(input: &DeriveInput) -> proc_macro2::TokenStream {
    let generic_params = input.generic_params();
    let generic_keys = input.generic_keys();
    let where_predicates = input.where_predicates();
    let ident = &input.ident;
    let provider_type = quote! { #ident<#(#generic_keys),*> };
    let sources = gen_sources(
        ident,
        &generic_params,
        &provider_type,
        &where_predicates,
        &[],
        &[],
    );
    let methods = gen_methods(ident, &generic_params, &generic_keys, &where_predicates);
    quote! {
        #sources
        #methods
    }
}

/// The `provide` and `iter` methods of a provider or scope.
fn gen_methods(
    ident: &Ident,
    generic_params: &[&GenericParam],
    generic_keys: &[proc_macro2::TokenStream],
    where_predicates: &proc_macro2::TokenStream,
) -> proc_macro2::TokenStream {
    let requested = fresh_ident(format_ident!("Njecty"), &quote! { #(#generic_params)* });
    quote! {
        impl<#(#generic_params),*> #ident<#(#generic_keys),*>
        where #where_predicates
        {
            /// Provides a value of the requested type.
            ///
            /// The provider implements `nject::Provider` for each type it provides: generic code
            /// can require them in bounds.
            #[inline]
            pub fn provide<'prov, #requested>(&'prov self) -> #requested
            where Self: ::nject::Provider<'prov, #requested>
            {
                <Self as ::nject::Provider<'prov, #requested>>::provide(self)
            }
        }

        impl<#(#generic_params),*> #ident<#(#generic_keys),*>
        where #where_predicates
        {
            /// Iterates over the values of the requested type exported by the imported modules, in
            /// import order and in the order each module writes them, then over those given by the
            /// `#[provide]` attributes, in the order they are written. In a scope, the scope's
            /// modules come after its provider's modules, and its fields and `#[provide]`s after
            /// its provider's `#[provide]`s. The last value is the one `provide` returns.
            ///
            /// The provider implements `nject::Iterable` for each type it iterates over: generic
            /// code can require them in bounds.
            // Returns the concrete iterator of providers, rather than `<Self as Iterable>::Iter`:
            // a missing export is then reported with its type, instead of `iter` not being found.
            // It only requires `Iterable`, without its `Iter` type: generic code bounded by
            // `Self: Iterable<'prov, T>` can call it.
            #[inline]
            pub fn iter<'prov, #requested>(&'prov self) -> ::nject::Iter<'prov, Self, #requested>
            where Self: ::nject::Iterable<'prov, #requested>
            {
                ::nject::Iter::new(self)
            }
        }
    }
}

struct ImportedModule {
    /// The module type, through its alias if it is concrete (see `ImportAlias`).
    ty: proc_macro2::TokenStream,
    /// The path of its field from `self`.
    path: proc_macro2::TokenStream,
    /// Whether the module type uses the generic params of the provider or scope.
    is_generic: bool,
}

/// The `nject::ImportAt` impls of a provider's `#[import]` fields, with the module types and
/// field paths its other impls use (see `ImportAlias`).
fn gen_imports_for_import_attr(
    ident: &Ident,
    generic_params: &[&GenericParam],
    generic_keys: &[proc_macro2::TokenStream],
    where_predicates: &proc_macro2::TokenStream,
    fields: &[&Field],
    import_attr_indexes: &[usize],
) -> syn::Result<(Vec<proc_macro2::TokenStream>, Vec<ImportedModule>)> {
    let mut outputs = Vec::new();
    let mut modules = Vec::new();
    for i in import_attr_indexes {
        let field = fields[*i];
        ensure_path_import(&field.ty)?;
        let member = member(field, *i);
        let alias = ImportAlias::new(
            &import_alias_ident(ident, &member),
            &field.ty,
            generic_params,
        );
        outputs.push(alias.definition);
        modules.push(ImportedModule {
            ty: alias.module,
            path: member.to_token_stream(),
            is_generic: alias.is_generic,
        });
    }
    let provider_type = quote! { #ident<#(#generic_keys),*> };
    outputs.extend(gen_import_impls(
        &provider_type,
        generic_params,
        where_predicates,
        &modules,
    ));
    Ok((outputs, modules))
}

/// The `nject::__private::ImportAt` impls of a provider or scope (`self_type`), iterating over the
/// exports of its imports, keyed by field number from 1 so generic or overlapping imports never
/// conflict in coherence.
fn gen_import_impls(
    self_type: &proc_macro2::TokenStream,
    generic_params: &[&GenericParam],
    where_predicates: &proc_macro2::TokenStream,
    modules: &[ImportedModule],
) -> Vec<proc_macro2::TokenStream> {
    let module_tys = modules.iter().map(|m| &m.ty);
    let names = quote! { #self_type #(#generic_params)* #where_predicates #(#module_tys)* };
    let requested = fresh_ident(format_ident!("Njecty"), &names);
    modules
        .iter()
        .enumerate()
        .map(|(index, ImportedModule { ty: module, path, .. })| {
            let number = proc_macro2::Literal::usize_unsuffixed(index + 1);
            // See the `ProvideAt` impls of the imports in `gen_sources` for `AsModule<&'prov ()>`.
            let as_module = quote! { <#module as ::nject::__private::AsModule<&'prov ()>> };
            let iterate = quote! { ::nject::__private::IterateModule<'prov, #requested, #self_type> };
            quote! {
                impl<'prov, #(#generic_params,)* #requested> ::nject::__private::ImportAt<'prov, ::nject::__private::At<#number>, #requested> for #self_type
                    where
                        #where_predicates
                        #module: ::nject::__private::AsModule<&'prov ()>,
                        #as_module::Module: #iterate,
                {
                    #[inline]
                    fn nth_export(&'prov self, index: usize) -> ::core::option::Option<#requested> {
                        <#as_module::Module as #iterate>::nth(#as_module::as_module(&self.#path), self, index)
                    }
                }
            }
        })
        .collect()
}

/// The module of an imported field, as the generated impls name it: through a hidden type
/// alias rather than repeating the type, so that an invalid type
/// (ex: a generic module imported without its generic args) is reported once, for the alias, and
/// the impls using it add no errors.
///
/// A module type using the provider's generic params (ex: `Module<T>`) is used as written: an alias
/// would need their bounds (ex: `B: Backend` for `Module<B::Db>`).
struct ImportAlias {
    /// The alias, or the module type.
    module: proc_macro2::TokenStream,
    /// The alias's definition, if any.
    definition: proc_macro2::TokenStream,
    /// Whether the module type uses generic params (then it has no alias).
    is_generic: bool,
}

/// The name of the alias of the module imported by the `field` of the `provider` (or scope).
///
/// It has the provider's location: rustc's suggestions for an invalid module type (ex: add a
/// lifetime param) then point at the provider for the alias too, and duplicate the struct field's
/// error, which rustc reports once.
fn import_alias_ident(provider: &Ident, field: &Member) -> Ident {
    format_ident!(
        "__NjectImport{}_{}",
        provider,
        field.to_token_stream().to_string().trim_start_matches("r#"),
        span = provider.span()
    )
}

impl ImportAlias {
    fn new(ident: &Ident, field_ty: &Type, generic_params: &[&GenericParam]) -> Self {
        // Check a concrete borrowed module at the declaration, even when the borrow itself
        // names a generic lifetime. `AsModule` checks references hidden by aliases or generics.
        let module = match field_ty {
            Type::Reference(r) => r.elem.to_token_stream(),
            _ => field_ty.to_token_stream(),
        };
        let (mut idents, mut lifetimes) = (Vec::new(), Vec::new());
        collect_names(module.clone(), &mut idents, &mut lifetimes);
        let generic = generic_params.iter().any(|p| match p {
            GenericParam::Lifetime(l) => lifetimes.contains(&l.lifetime.ident.to_string()),
            GenericParam::Type(t) => idents.contains(&t.ident.to_string()),
            GenericParam::Const(c) => idents.contains(&c.ident.to_string()),
        });
        if generic {
            return Self {
                module: field_ty.to_token_stream(),
                definition: quote! {},
                is_generic: true,
            };
        }
        let check_borrow = matches!(field_ty, Type::Reference(_)).then(|| {
            quote! {
                fn borrow<M: ::nject::__private::BorrowableModule>() {}
                let _ = borrow::<<#ident as ::nject::__private::AsModule>::Module>;
            }
        });
        Self {
            is_generic: false,
            module: quote! { #ident },
            // The lints of the module type are reported for the struct field: not twice.
            definition: quote! {
                #[doc(hidden)]
                #[allow(non_camel_case_types, unused_qualifications)]
                type #ident = #module;

                // Reject a concrete non-module at its declaration even if nothing is requested.
                // A parameterized import is checked when its exports are selected.
                const _: () = {
                    fn check<M: ::nject::__private::AsModule>() {}
                    let _ = check::<#ident>;
                    #check_borrow
                };
            },
        }
    }
}

/// The identifiers and lifetime names (without `'`) of the tokens.
fn collect_names(
    tokens: proc_macro2::TokenStream,
    idents: &mut Vec<String>,
    lifetimes: &mut Vec<String>,
) {
    let mut after_quote = false;
    for token in tokens {
        match &token {
            TokenTree::Group(g) => collect_names(g.stream(), idents, lifetimes),
            TokenTree::Ident(i) if after_quote => lifetimes.push(i.to_string()),
            TokenTree::Ident(i) => idents.push(i.to_string()),
            _ => {}
        }
        after_quote = matches!(&token, TokenTree::Punct(p) if p.as_char() == '\'');
    }
}

/// A provider's sources: imports, then `#[provide]`s, numbered from 1. The source trees can
/// name private types: use them in bounds and bodies only, not as public associated types.
///
/// Without modules and `#[provide]`s, nothing to select: the provider implements `Provider`
/// directly, for its injectable types. Its compile errors then show the bound that fails more
/// often (ex: a module that `init!` must list before another).
fn gen_sources(
    ident: &Ident,
    provider_generics: &[&GenericParam],
    provider_type: &proc_macro2::TokenStream,
    where_predicates: &proc_macro2::TokenStream,
    modules: &[ImportedModule],
    entries: &[ProvideEntry],
) -> proc_macro2::TokenStream {
    let types = entries.iter().map(|e| &e.ty);
    let module_tys = modules.iter().map(|m| &m.ty);
    let names = quote! { #provider_type #(#provider_generics)* #where_predicates #(#module_tys)* #(#types)* };
    let requested = fresh_ident(format_ident!("Njecty"), &names);
    let out = fresh_ident(format_ident!("nject_out"), &names);
    let short = Lifetime::new(&format!("'{out}"), out.span());
    let request = fresh_ident(format_ident!("NjectRequest"), &names);
    // The impls are hidden from the docs: their bounds name the provider's private sources, and
    // the documented `provide` and `iter` methods require them.
    let injectable_impl = |trait_ref: proc_macro2::TokenStream,
                           method: proc_macro2::TokenStream| {
        quote! {
            #[doc(hidden)]
            impl<'prov, #(#provider_generics,)* #requested> #trait_ref for #provider_type
                where #requested: ::nject::Injectable<'prov, #provider_type>, #where_predicates
            {
                #[inline]
                fn #method(&'prov self) -> #requested {
                    <#requested as ::nject::Injectable<'prov, #provider_type>>::inject(self)
                }
            }
        }
    };
    if modules.is_empty() && entries.is_empty() {
        // No source: the value injected with the provider (see `nject::__private::KeyOf`).
        let provider = injectable_impl(
            quote! { ::nject::Provider<'prov, #requested> },
            quote! { provide },
        );
        return quote! {
            #provider

            #[doc(hidden)]
            impl<'prov, #(#provider_generics,)* #request> ::nject::__private::KeyOf<#request, &'prov ()> for #provider_type
                where #where_predicates
            {
                type K = (::nject::__private::Bool<false>, ::nject::__private::At<0>, ::nject::__private::Bool<false>, ::nject::__private::At<0>);
            }
        };
    }
    let numbers = (1..=modules.len() + entries.len())
        .map(proc_macro2::Literal::usize_unsuffixed)
        .collect::<Vec<_>>();
    let (module_numbers, provide_numbers) = numbers.split_at(modules.len());
    // `AsModule<&'prov ()>` names `'prov`: a bound naming no param of the impl would be checked
    // where the provider is declared, adding misleading errors for an import that isn't a module.
    // `&'prov Self` would require the provider to outlive `'prov`, which a bound for every provider
    // borrow (`for<'p>`, ex: in generic code) only satisfies with a `'static` provider.
    let module_impls = modules.iter().zip(module_numbers).map(
        |(ImportedModule { ty: module, path, .. }, number)| {
            quote! {
                impl<'prov, #(#provider_generics,)* #requested> ::nject::__private::ProvideAt<'prov, #requested, ::nject::__private::At<#number>> for #provider_type
                    where
                        #where_predicates
                        #module: ::nject::__private::AsModule<&'prov ()>,
                        <#module as ::nject::__private::AsModule<&'prov ()>>::Module: ::nject::__private::ModuleProvide<'prov, #requested, #provider_type>,
                {
                    #[inline]
                    fn provide_at(&'prov self) -> #requested {
                        <<#module as ::nject::__private::AsModule<&'prov ()>>::Module as ::nject::__private::ModuleProvide<'prov, #requested, #provider_type>>::module_provide(
                            <#module as ::nject::__private::AsModule<&'prov ()>>::as_module(&self.#path),
                            self,
                        )
                    }
                }

                // For the temporary providers of the structs it creates: a long reference for the
                // borrow (see `nject::__private::LongLeaf`).
                impl<'prov, #(#provider_generics,)* #requested> ::nject::__private::ProvideAtBorrow<'prov, #requested, ::nject::__private::At<#number>> for #provider_type
                    where
                        #where_predicates
                        #module: ::nject::__private::AsModule<&'prov ()>,
                        <#module as ::nject::__private::AsModule<&'prov ()>>::Module: ::nject::__private::ModuleProvideShort<'prov, #requested, #provider_type>,
                {
                    #[inline]
                    fn provide_at_borrow(&'prov self) -> #requested {
                        <<#module as ::nject::__private::AsModule<&'prov ()>>::Module as ::nject::__private::ModuleProvideShort<'prov, #requested, #provider_type>>::module_provide_short(
                            <#module as ::nject::__private::AsModule<&'prov ()>>::as_module(&self.#path),
                            self,
                        )
                    }
                }
            }
        },
    );
    // A body using the provider gets its view at its position (see `nject::__private::View`).
    let view = Ident::new("__nject_self", Span::call_site());
    let bodies = entries
        .iter()
        .zip(provide_numbers)
        .map(|(ProvideEntry { ty, body, .. }, number)| {
            let (body, uses_self) = view_self(body.clone(), &view);
            let own = borrow_fn(ty.clone());
            match uses_self {
                true => (
                    quote! {
                        let #view = ::nject::__private::View::<Self, #own, #number>::of(self);
                        #body
                    },
                    true,
                ),
                false => (body, false),
            }
        })
        .collect::<Vec<_>>();
    // Then the provider gives its sources to its views too, resolving their factory inputs with
    // the view requesting them (see `nject::__private::ProvideVia`).
    let viewed = bodies.iter().any(|(_, uses_self)| *uses_self);
    let requester = fresh_ident(format_ident!("NjectRequester"), &names);
    let limit = fresh_ident(format_ident!("NJECT_LIMIT"), &names);
    let requester_value = Ident::new("__nject_requester", Span::mixed_site());
    let provide_impls = entries.iter().zip(provide_numbers).zip(&bodies).map(
        |((ProvideEntry { ty, inputs, lazy, .. }, number), (body, uses_self))| {
            // An input asking for the type of its `#[provide]` gets the source before it (see
            // `nject::__private::Previous`).
            let own = borrow_fn(ty.clone());
            let requests = inputs
                .iter()
                .map(|(_, request)| {
                    quote! { ::nject::__private::Previous<#request, #own, ::nject::__private::Number<#number>> }
                })
                .collect::<Vec<_>>();
            let parsed = syn::parse2::<Type>(ty.clone()).ok();
            // Compile the factory once, including any local statics. For lazy fields the method
            // returns T, and both the call and its input requests run inside `get_or_init`.
            let method = format_ident!("__nject_provide_{}", number.to_string());
            let params = (0..requests.len())
                .map(|i| Ident::new(&format!("__nject_input_{i}"), Span::mixed_site()))
                .collect::<Vec<_>>();
            let body_method = (viewed && !matches!(lazy, Some(LazyEntry::Root { .. }))).then(|| {
                let result = match (lazy, &parsed) {
                    (Some(LazyEntry::Field(_)), Some(Type::Reference(r))) => r.elem.to_token_stream(),
                    _ => ty.clone(),
                };
                let bindings = inputs.iter().map(|(binding, _)| binding);
                quote! {
                    impl<#(#provider_generics),*> #provider_type
                        where #where_predicates
                    {
                        #[doc(hidden)]
                        #[inline]
                        fn #method<'prov>(&'prov self, #(#params: <#requests as ::nject::__private::Request<&'prov ()>>::Value),*) -> #result {
                            #(let #bindings = #params;)*
                            #body
                        }
                    }
                }
            });
            // A lazy input uses all the owner's sources, but if requested from a view must
            // preserve that view's limit on calls to bodies using `self` (see `OwnerView`).
            let lazy_inputs = matches!(lazy, Some(LazyEntry::Field(_))) && !inputs.is_empty();
            let (via_params, via_ty) = if lazy_inputs {
                (
                    quote! { #requester, const #limit: usize },
                    quote! { ::nject::__private::View<Self, #requester, #limit> },
                )
            } else {
                (quote! { #requester }, quote! { #requester })
            };
            // A body using the provider requires the view requesting it to come after it. An error
            // points at its type.
            let reach = uses_self.then(|| {
                let span = parsed.as_ref().map_or_else(Span::call_site, Spanned::span);
                quote_spanned! {span=>
                    #via_ty: ::nject::__private::Reach<#number>,
                    <#via_ty as ::nject::__private::Reach<#number>>::Before: ::nject::__private::WrittenBefore,
                }
            });
            // The impl giving the value, and the impl for the borrow for a long reference (see
            // `nject::__private::LongLeaf`): `ProvideAt` for the provider itself, resolving the
            // inputs with `self`, or with `via`, `ProvideVia` for its views, resolving them with
            // the view requesting the value.
            let impls = |via: bool| {
                // A `#[lazy]` value is resolved by the provider, rather than by the view requesting
                // it (see `LazyEntry`).
                let (value, value_ty) = match (via, lazy) {
                    (true, _) if lazy_inputs => (
                        quote! { ::nject::__private::OwnerView::<Self, #limit>::of(self) },
                        quote! { ::nject::__private::OwnerView<Self, #limit> },
                    ),
                    (true, None) => (requester_value.to_token_stream(), requester.to_token_stream()),
                    _ => (quote! { self }, quote! { Self }),
                };
                let values = requests
                    .iter()
                    .map(|request| request_value(request, &value, &value_ty))
                    .collect::<Vec<_>>();
                let body = if viewed {
                    quote! { self.#method(#(#values),*) }
                } else {
                    let bindings = inputs.iter().map(|(binding, _)| binding);
                    quote! {
                        #(let #bindings = #values;)*
                        #body
                    }
                };
                let body = match lazy {
                    Some(LazyEntry::Field(path)) => crate::lazy::value(path, body),
                    _ => body,
                };
                let mut bounds = RequestBounds::new(&names);
                for request in &requests {
                    bounds.add(&value_ty, request, &quote! { 'prov });
                }
                let (key_params, bounds) = (bounds.params(), bounds.predicates());
                let key = quote! { ::nject::__private::At<#number> };
                let (generics, key, param, predicates) = match via {
                    true => {
                        let pattern = match requests.is_empty() || lazy.is_some() {
                            true => quote! { _ },
                            false => requester_value.to_token_stream(),
                        };
                        (
                            quote! { #(#provider_generics,)* #key_params #via_params },
                            quote! { #key, #via_ty },
                            quote! { , #pattern: &'prov #via_ty },
                            reach.clone(),
                        )
                    }
                    false => (
                        quote! { #(#provider_generics,)* #key_params },
                        key,
                        quote! {},
                        None,
                    ),
                };
                let (provide, provide_fn) = match via {
                    true => (format_ident!("ProvideVia"), format_ident!("provide_via")),
                    false => (format_ident!("ProvideAt"), format_ident!("provide_at")),
                };
                let (provide_borrow, provide_borrow_fn) = (
                    format_ident!("{provide}Borrow"),
                    format_ident!("{provide_fn}_borrow"),
                );
                let (output_param, outlives, output_ty, result) = match &parsed {
                    Some(parsed) => shorten_shared_ref(parsed, body.clone(), &short),
                    None => (quote! {}, quote! {}, ty.clone(), body.clone()),
                };
                // Ask the root for the actual output lifetime. A bound naming `&'prov T`
                // would require T: 'prov even where the scope only gives a shorter reference.
                let (bounds, result) = match lazy {
                    Some(LazyEntry::Root { provider_type, number, path }) => {
                        let provide_at = quote! {
                            ::nject::__private::ProvideAt<'prov, #output_ty, ::nject::__private::At<#number>>
                        };
                        (
                            quote! { #provider_type: #provide_at, },
                            quote! { <#provider_type as #provide_at>::provide_at(self.#path) },
                        )
                    }
                    _ => (bounds, result),
                };
                let borrow_impl = parsed.as_ref().filter(|p| is_long_ref(p)).map(|parsed| {
                    let (output_param, outlives, output_ty, result) =
                        shorten_shared_ref_to_borrow(parsed, body.clone(), &short);
                    quote! {
                        impl<'prov, #output_param #generics> ::nject::__private::#provide_borrow<'prov, #output_ty, #key> for #provider_type
                            where #outlives #where_predicates #bounds #predicates
                        {
                            #[inline]
                            fn #provide_borrow_fn(&'prov self #param) -> #output_ty {
                               #result
                            }
                        }
                    }
                });
                quote! {
                    impl<'prov, #output_param #generics> ::nject::__private::#provide<'prov, #output_ty, #key> for #provider_type
                        where #outlives #where_predicates #bounds #predicates
                    {
                        #[inline]
                        fn #provide_fn(&'prov self #param) -> #output_ty {
                           #result
                        }
                    }

                    #borrow_impl
                }
            };
            let (provided, via) = (impls(false), viewed.then(|| impls(true)));
            quote! {
                #body_method
                #provided
                #via
            }
        },
    );
    // The imports, for the views: their exports resolve their inputs with the view requesting them.
    let module_via_impls = modules.iter().zip(module_numbers).filter(|_| viewed).map(
        |(ImportedModule { ty: module, path, .. }, number)| {
            let as_module = quote! { <#module as ::nject::__private::AsModule<&'prov ()>> };
            let provide = quote! { ::nject::__private::ModuleProvide<'prov, #requested, #requester> };
            let provide_short = quote! { ::nject::__private::ModuleProvideShort<'prov, #requested, #requester> };
            let iterate = quote! { ::nject::__private::IterateModule<'prov, #requested, #requester> };
            quote! {
                impl<'prov, #(#provider_generics,)* #requested, #requester> ::nject::__private::ProvideVia<'prov, #requested, ::nject::__private::At<#number>, #requester> for #provider_type
                    where
                        #where_predicates
                        #module: ::nject::__private::AsModule<&'prov ()>,
                        #as_module::Module: #provide,
                {
                    #[inline]
                    fn provide_via(&'prov self, #requester_value: &'prov #requester) -> #requested {
                        <#as_module::Module as #provide>::module_provide(#as_module::as_module(&self.#path), #requester_value)
                    }
                }

                impl<'prov, #(#provider_generics,)* #requested, #requester> ::nject::__private::ProvideViaBorrow<'prov, #requested, ::nject::__private::At<#number>, #requester> for #provider_type
                    where
                        #where_predicates
                        #module: ::nject::__private::AsModule<&'prov ()>,
                        #as_module::Module: #provide_short,
                {
                    #[inline]
                    fn provide_via_borrow(&'prov self, #requester_value: &'prov #requester) -> #requested {
                        <#as_module::Module as #provide_short>::module_provide_short(#as_module::as_module(&self.#path), #requester_value)
                    }
                }

                impl<'prov, #(#provider_generics,)* #requested, #requester> ::nject::__private::ImportVia<'prov, ::nject::__private::At<#number>, #requested, #requester> for #provider_type
                    where
                        #where_predicates
                        #module: ::nject::__private::AsModule<&'prov ()>,
                        #as_module::Module: #iterate,
                {
                    #[inline]
                    fn nth_export_via(&'prov self, #requester_value: &'prov #requester, index: usize) -> ::core::option::Option<#requested> {
                        <#as_module::Module as #iterate>::nth(#as_module::as_module(&self.#path), #requester_value, index)
                    }
                }
            }
        },
    );
    let modules_tree = crate::module::export_tree(
        &modules
            .iter()
            .zip(module_numbers)
            .map(|(ImportedModule { ty: module, .. }, number)| {
                quote! { ::nject::__private::ModuleLeaf<#module, #number> }
            })
            .collect::<Vec<_>>(),
    );
    let value_leaves = |long_leaf: proc_macro2::TokenStream| {
        crate::module::export_tree(
            &entries
                .iter()
                .zip(provide_numbers)
                .map(|(ProvideEntry { ty, .. }, number)| {
                    let long = syn::parse2::<Type>(ty.clone()).is_ok_and(|t| is_long_ref(&t));
                    let ty = borrow_fn(ty.clone());
                    match long {
                        true => quote! { #long_leaf<#ty, #number> },
                        false => quote! { ::nject::__private::Leaf<#ty, #number> },
                    }
                })
                .collect::<Vec<_>>(),
        )
    };
    let provides_tree = value_leaves(quote! { ::nject::__private::LongLeaf });
    let sources = quote! { ::nject::__private::Node<#modules_tree, #provides_tree> };
    // The selection of a request, from the marker of the sources (see `nject::__private::Sources`).
    let marker = SourcesMarker::new(
        ident,
        provider_generics,
        where_predicates,
        provider_type,
        &modules
            .iter()
            .map(|m| m.ty.to_token_stream())
            .collect::<Vec<_>>(),
        entries.iter().map(|e| e.ty.clone()),
    );
    let marker_ty = &marker.ty;
    let marker_sources = replace_self(sources.clone(), provider_type, None);
    let marker_modules = replace_self(modules_tree.clone(), provider_type, None);
    let (marker_params, marker_predicates) = (&marker.params, &marker.predicates);
    let marker_output = marker.declaration();
    let dep = quote! { ::nject::__private::Dep<#requested> };
    let provide_bound = request_bound(&quote! { Self }, &dep, &quote! { 'prov });
    let provide_value = request_value(&dep, &quote! { self }, &quote! { Self });
    // Generic imports may be the same module for some generic args: checked where the provider is
    // used. Concrete imports are checked where they're declared (see `distinct_imports_check`).
    let distinct_bound = (modules.len() > 1 && modules.iter().any(|m| m.is_generic))
        .then(|| quote! { #modules_tree: ::nject::__private::DistinctImports, });
    // Iteration covers the sources in selection order, imports then `#[provide]`s: the last
    // value is the provided one. Putting the source tree in bounds (never associated types)
    // keeps private modules and types private. With only imports or only `#[provide]`s, that tree
    // is iterated alone: in a `Node` with an empty tree, rustc would report a missing dependency
    // of a single source as a missing source (see `nject::Iterable`).
    let iterated = match (modules.is_empty(), entries.is_empty()) {
        (false, true) => modules_tree.clone(),
        (true, false) => provides_tree.clone(),
        _ => sources.clone(),
    };
    let iterable = quote! {
        #[doc(hidden)]
        impl<'prov, #(#provider_generics,)* #requested> ::nject::Iterable<'prov, #requested> for #provider_type
            where
                #iterated: ::nject::__private::IterateSources<'prov, Self, #requested>,
                #distinct_bound
                #where_predicates
        {
            type Iter
                = ::nject::Iter<'prov, Self, #requested>
            where
                Self: 'prov;

            #[inline]
            fn iter(&'prov self) -> Self::Iter {
                ::nject::Iter::new(self)
            }

            const LEN: usize = <#iterated as ::nject::__private::IterateSources<'prov, Self, #requested>>::LEN;

            #[inline]
            fn nth_value(&'prov self, index: usize) -> ::core::option::Option<#requested> {
                <#iterated as ::nject::__private::IterateSources<'prov, Self, #requested>>::nth_value(self, index)
            }
        }
    };
    let own = fresh_ident(format_ident!("NjectOwn"), &names);
    let position = fresh_ident(format_ident!("NJECT_POSITION"), &names);
    let below_own = quote! { ::nject::__private::BelowOwn<#iterated, #own, #position> };
    let iterate_via = viewed.then(|| {
        quote! {
            #[doc(hidden)]
            impl<'prov, #(#provider_generics,)* #requested, #requester, #own, const #position: usize> ::nject::__private::IterateVia<'prov, #requested, #requester, #own, #position> for #provider_type
                where
                    #below_own: ::nject::__private::IterateSources<'prov, #requester, #requested>,
                    #distinct_bound
                    #where_predicates
            {
                const LEN: usize = <#below_own as ::nject::__private::IterateSources<'prov, #requester, #requested>>::LEN;

                #[inline]
                fn nth_via(#requester_value: &'prov #requester, index: usize) -> ::core::option::Option<#requested> {
                    <#below_own as ::nject::__private::IterateSources<'prov, #requester, #requested>>::nth_value(#requester_value, index)
                }
            }
        }
    });
    quote! {
        #(#module_impls)*
        #(#module_via_impls)*
        #(#provide_impls)*
        #iterable
        #iterate_via
        #marker_output

        #[doc(hidden)]
        impl<'prov, #(#marker_params,)* #request> ::nject::__private::Sources<#request, &'prov ()> for #marker_ty
            where
                #request: ::nject::__private::Request<&'prov ()>,
                <#request as ::nject::__private::Request<&'prov ()>>::Bound: ::nject::__private::SelectBounded<#request, &'prov (), #marker_sources, #marker_modules>,
                #marker_predicates
        {
            const SELECTION: ::nject::__private::Selection = <<#request as ::nject::__private::Request<&'prov ()>>::Bound as ::nject::__private::SelectBounded<#request, &'prov (), #marker_sources, #marker_modules>>::SELECTION;
        }

        // The key of a request (see `nject::__private::KeyOf`): from the marker of the sources.
        #[doc(hidden)]
        impl<'prov, #(#provider_generics,)* #request> ::nject::__private::KeyOf<#request, &'prov ()> for #provider_type
            where
                #marker_ty: ::nject::__private::KeyFrom<#request, &'prov ()>,
                #where_predicates
        {
            type K = <#marker_ty as ::nject::__private::KeyFrom<#request, &'prov ()>>::K;
        }

        #[doc(hidden)]
        impl<'prov, #(#provider_generics,)* #requested> ::nject::Provider<'prov, #requested> for #provider_type
            where
                #distinct_bound
                #provide_bound
                #where_predicates
        {
            #[inline]
            fn provide(&'prov self) -> #requested {
                #provide_value
            }
        }
    }
}

/// A marker type standing for the sources of a provider or a scope (see
/// `nject::__private::Sources`): the key of a request is built from its consts, which name neither
/// the provider's private types nor the generic params that its sources don't use. Generic code can
/// then select a source without bounds when the sources don't use the generic params. Its params
/// are the lifetimes of the provider, and the type and const params that its sources use, with
/// the bounds and `where` predicates naming no other param. It holds the provider type, or without
/// some of its params the module types, so that rustc infers the bounds that their types imply (ex:
/// `T: 'a` for `Module<'a, T>` holding a `&'a T`).
struct SourcesMarker {
    ident: Ident,
    /// The params, with their bounds.
    params: Vec<proc_macro2::TokenStream>,
    /// The fields of the declaration, using the params.
    phantoms: Vec<proc_macro2::TokenStream>,
    predicates: proc_macro2::TokenStream,
    ty: proc_macro2::TokenStream,
}

impl SourcesMarker {
    fn new(
        owner: &Ident,
        generics: &[&GenericParam],
        where_predicates: &proc_macro2::TokenStream,
        provider_type: &proc_macro2::TokenStream,
        module_types: &[proc_macro2::TokenStream],
        value_types: impl Iterator<Item = proc_macro2::TokenStream>,
    ) -> Self {
        let source_types = module_types
            .iter()
            .cloned()
            .chain(value_types)
            .map(|ty| syn::parse2::<Type>(replace_self(ty, provider_type, None)).ok())
            .collect::<Vec<_>>();
        let used = |param: &GenericParam| match param {
            GenericParam::Lifetime(_) => true,
            _ => source_types.iter().any(|ty| match (ty, param) {
                (Some(ty), GenericParam::Const(c)) => {
                    names_any(ty.to_token_stream(), &[c.ident.to_token_stream()])
                }
                (Some(ty), _) => uses_params(&[param], ty),
                // A type that doesn't parse may use any param.
                (None, _) => true,
            }),
        };
        let (kept, dropped): (Vec<&GenericParam>, Vec<&GenericParam>) =
            generics.iter().copied().partition(|p| used(p));
        let dropped_names = dropped.iter().map(|p| param_name(p)).collect::<Vec<_>>();
        let names_dropped = |tokens: proc_macro2::TokenStream| names_any(tokens, &dropped_names);
        let params = kept
            .iter()
            .map(|p| match names_dropped(p.to_token_stream()) {
                // Its bounds name a dropped param: without them.
                true => bare_param(p),
                false => p.to_token_stream(),
            })
            .collect::<Vec<_>>();
        let predicates = match dropped.is_empty() {
            true => where_predicates.clone(),
            false => {
                let parsed = syn::parse::Parser::parse2(
                    Punctuated::<syn::WherePredicate, Token![,]>::parse_terminated,
                    where_predicates.clone(),
                )
                .unwrap_or_default();
                let kept = parsed
                    .into_iter()
                    .filter(|p| !names_dropped(p.to_token_stream()));
                quote! { #(#kept,)* }
            }
        };
        let phantoms = match dropped.is_empty() {
            true => vec![quote! { *const #provider_type }],
            false => kept
                .iter()
                .filter_map(|p| match p {
                    GenericParam::Lifetime(l) => {
                        let lifetime = &l.lifetime;
                        Some(quote! { &#lifetime () })
                    }
                    GenericParam::Type(t) => {
                        let ident = &t.ident;
                        Some(quote! { *const #ident })
                    }
                    GenericParam::Const(_) => None,
                })
                .chain(module_types.iter().map(|ty| {
                    let ty = replace_self(ty.clone(), provider_type, None);
                    quote! { *const #ty }
                }))
                .collect(),
        };
        let ident = format_ident!("__NjectSources{}", owner);
        let keys = kept.iter().map(|p| param_name(p));
        let ty = quote! { #ident<#(#keys),*> };
        Self {
            ident,
            params,
            phantoms,
            predicates,
            ty,
        }
    }

    fn declaration(&self) -> proc_macro2::TokenStream {
        let (ident, params, phantoms) = (&self.ident, &self.params, &self.phantoms);
        let predicates = &self.predicates;
        let doc = format!(
            "The sources of `{}`, for the selection of its requests.",
            &ident.to_string()["__NjectSources".len()..]
        );
        quote! {
            #[doc = #doc]
            #[doc(hidden)]
            pub struct #ident<#(#params),*>(::core::marker::PhantomData<(#(#phantoms,)*)>)
                where #predicates;
        }
    }
}

/// The name of a generic param, as an argument (ex: `'a`, `T`, `N`).
fn param_name(param: &GenericParam) -> proc_macro2::TokenStream {
    match param {
        GenericParam::Lifetime(l) => l.lifetime.to_token_stream(),
        GenericParam::Type(t) => t.ident.to_token_stream(),
        GenericParam::Const(c) => c.ident.to_token_stream(),
    }
}

/// A generic param without bounds (an unsized type param is allowed).
fn bare_param(param: &GenericParam) -> proc_macro2::TokenStream {
    match param {
        GenericParam::Lifetime(l) => l.lifetime.to_token_stream(),
        GenericParam::Type(t) => {
            let ident = &t.ident;
            quote! { #ident: ?::core::marker::Sized }
        }
        GenericParam::Const(c) => {
            let (ident, ty) = (&c.ident, &c.ty);
            quote! { const #ident: #ty }
        }
    }
}

/// Whether tokens name one of `names` (params: identifiers or lifetimes), including in groups.
fn names_any(tokens: proc_macro2::TokenStream, names: &[proc_macro2::TokenStream]) -> bool {
    let names = names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    fn visit(tokens: proc_macro2::TokenStream, names: &[String]) -> bool {
        let mut after_apostrophe = false;
        tokens.into_iter().any(|token| {
            let found = match &token {
                TokenTree::Ident(i) => {
                    let name = match after_apostrophe {
                        true => format!("'{i}"),
                        false => i.to_string(),
                    };
                    names.contains(&name)
                }
                TokenTree::Group(g) => visit(g.stream(), names),
                _ => false,
            };
            after_apostrophe = matches!(&token, TokenTree::Punct(p) if p.as_char() == '\'');
            found
        })
    }
    visit(tokens, &names)
}

/// Rejects a module imported more than once, compared by type: whatever the paths, aliases or
/// generic args naming it. `own` are the imports of a provider, or of a scope, and `outer` its
/// provider's imports, checked with the provider. Imports using generic params are checked where
/// the provider is used, in the bounds of its impls (see `gen_sources`).
fn distinct_imports_check(
    own: &[ImportedModule],
    outer: &[ImportedModule],
) -> proc_macro2::TokenStream {
    if own.is_empty()
        || own.len() + outer.len() < 2
        || own.iter().chain(outer).any(|m| m.is_generic)
    {
        return quote! {};
    }
    let tree = |modules: &[ImportedModule]| {
        crate::module::export_tree(
            &modules
                .iter()
                .enumerate()
                .map(|(i, m)| {
                    let (ty, number) = (&m.ty, proc_macro2::Literal::usize_unsuffixed(i + 1));
                    quote! { ::nject::__private::ModuleLeaf<#ty, #number> }
                })
                .collect::<Vec<_>>(),
        )
    };
    let (own, outer) = (tree(own), tree(outer));
    quote! {
        const _: () = {
            fn check<Own, Outer>()
            where
                Own: ::nject::__private::DistinctImports + ::nject::__private::ImportsDisjoint<Outer>,
            {
            }
            let _ = check::<#own, #outer>;
        };
    }
}

/// Fails if a module is imported twice with the same name (ex: `#[import] A` and
/// `#[import] &'a A`), with an error on the second import. Different generic args are different
/// modules (ex: `Module<u8>` and `Module<u16>`). The other duplicates (ex: through an alias) are
/// found by type: see `distinct_imports_check`.
fn ensure_unique_imports<'a>(types: impl IntoIterator<Item = &'a Type>) -> syn::Result<()> {
    let mut imported = Vec::new();
    for ty in types {
        let module = match ty {
            Type::Reference(r) => &*r.elem,
            _ => ty,
        };
        let key = import_key(module);
        if imported.contains(&key) {
            return Err(syn::Error::new_spanned(
                ty,
                "this module is already imported: a provider imports each module once, including in its scopes",
            ));
        }
        imported.push(key);
    }
    Ok(())
}

/// Fails if an imported field isn't a module path, or a reference to one.
fn ensure_path_import(ty: &Type) -> syn::Result<()> {
    let module = match ty {
        Type::Reference(r) => &*r.elem,
        _ => ty,
    };
    match module {
        Type::Path(p) if !p.path.segments.is_empty() => Ok(()),
        _ => Err(syn::Error::new_spanned(
            ty,
            "Unsupported import type: expected a path type",
        )),
    }
}

struct GenUnifiedScopeImportsInput<'a> {
    /// The scope's provider.
    root_ident: &'a Ident,
    scope_ident: &'a Ident,
    scope_generic_params: &'a [&'a GenericParam],
    scope_generic_keys: &'a [proc_macro2::TokenStream],
    where_predicates: &'a proc_macro2::TokenStream,
    root_path: &'a syn::Index,
    root_fields: &'a [&'a Field],
    root_import_attr_indexes: &'a [usize],
    scope_fields: &'a [&'a Field],
    scope_import_field_indexes: &'a [usize],
}

/// The `nject::__private::ImportAt` impls of a scope, for its root's imports then its own, with the
/// module types of all of them: the scope's `Provider<T>` and `Iterable<T>` impls cover all their
/// exports.
fn gen_unified_scope_imports(
    GenUnifiedScopeImportsInput {
        root_ident,
        scope_ident,
        scope_generic_params,
        scope_generic_keys,
        where_predicates,
        root_path,
        root_fields,
        root_import_attr_indexes,
        scope_fields,
        scope_import_field_indexes,
    }: GenUnifiedScopeImportsInput<'_>,
) -> syn::Result<(Vec<proc_macro2::TokenStream>, Vec<ImportedModule>)> {
    // The root's modules use its aliases (see `gen_imports_for_import_attr`), the scope's own
    // modules their own.
    let mut outputs = Vec::new();
    let mut modules = Vec::new();
    for i in root_import_attr_indexes {
        let field = root_fields[*i];
        let member = member(field, *i);
        let alias = ImportAlias::new(
            &import_alias_ident(root_ident, &member),
            &field.ty,
            scope_generic_params,
        );
        modules.push(ImportedModule {
            ty: alias.module,
            path: quote! { #root_path.#member },
            is_generic: alias.is_generic,
        });
    }
    for i in scope_import_field_indexes {
        let field = scope_fields[*i];
        ensure_path_import(&field.ty)?;
        // The scope struct's fields are unnamed.
        let member = Member::Unnamed((*i).into());
        let alias = ImportAlias::new(
            &import_alias_ident(scope_ident, &member),
            &field.ty,
            scope_generic_params,
        );
        outputs.push(alias.definition);
        modules.push(ImportedModule {
            ty: alias.module,
            path: member.to_token_stream(),
            is_generic: alias.is_generic,
        });
    }
    let scope_type = quote! { #scope_ident<#(#scope_generic_keys),*> };
    outputs.extend(gen_import_impls(
        &scope_type,
        scope_generic_params,
        where_predicates,
        &modules,
    ));
    Ok((outputs, modules))
}

/// A value given by a `#[provide]`: its type, and the body creating it (`self` is the provider),
/// after its factory inputs.
struct ProvideEntry {
    ty: proc_macro2::TokenStream,
    body: proc_macro2::TokenStream,
    /// The factory inputs: their bindings (`pattern: type`), and their requests (see
    /// `input_request`), for their bounds. Even concrete providers need these: otherwise a factory
    /// which selects itself compiles into unbounded runtime recursion.
    inputs: Vec<(proc_macro2::TokenStream, proc_macro2::TokenStream)>,
    /// For a `#[lazy]` field, how its value is cached (see `LazyEntry`): `body` creates it.
    lazy: Option<LazyEntry>,
}

/// The value of a `#[lazy]` field (see `nject::Lazy`), cached in the field: its inputs are resolved
/// by the provider owning the field, whatever requests it, so that the value doesn't depend on it.
/// Requests from a body using `self` keep the limit on which bodies they can reach, even when
/// switching to the owner's sources (`nject::__private::OwnerView`).
enum LazyEntry {
    /// A field of the provider or of the scope: its path from `self` (ex: `self.db`).
    Field(proc_macro2::TokenStream),
    /// A field of a scope's provider, given by the provider: its type, its source number there,
    /// and the path to it from the scope.
    Root {
        provider_type: proc_macro2::TokenStream,
        number: usize,
        path: syn::Index,
    },
}

/// The `#[provide]`s and `#[lazy]`s on the fields of a provider, in field order
/// (`fields_path_prefix`: the path to them from `self`).
fn provide_entries_on_fields(
    fields_path_prefix: &proc_macro2::TokenStream,
    fields: &[&Field],
    provide_attrs: &[Vec<&syn::Attribute>],
    lazy_fields: &[Option<LazyField>],
) -> Vec<ProvideEntry> {
    let mut entries = Vec::new();
    for (i, field) in fields.iter().enumerate() {
        let attrs = &provide_attrs[i];
        if attrs.is_empty() && lazy_fields[i].is_none() {
            continue;
        }
        let member = member(field, i);
        let path = quote! { self.#fields_path_prefix #member };
        entries.extend(attrs.iter().map(|a| {
            let (ty, body) = FieldFactoryExpr::of(a).field_value(field, path.clone());
            ProvideEntry {
                ty,
                body,
                inputs: Vec::new(),
                lazy: None,
            }
        }));
        // It gives `&T`, created by its factory, whose inputs are requested like those of a
        // struct-level `#[provide]`.
        if let Some(lazy) = &lazy_fields[i] {
            entries.push(ProvideEntry {
                ty: lazy.ty.to_token_stream(),
                body: lazy.factory.body.to_token_stream(),
                inputs: lazy
                    .inputs()
                    .map(|(binding, ty)| (binding, input_request(ty)))
                    .collect(),
                lazy: Some(LazyEntry::Field(path)),
            });
        }
    }
    entries
}

/// A scope receiving the struct-level `#[provide]`s of its provider.
struct ProvideScope<'a> {
    /// The scope's field referencing the provider.
    root_path: &'a syn::Index,
    /// The provider's type, usable in expressions (ex: `Root::<'a, T>`).
    provider_type: proc_macro2::TokenStream,
}

/// The struct-level `#[provide]`s, for the provider or, with `scope`, one of its scopes.
///
/// The attributes are written for the provider. In a scope, `self` is the scope, which derefs to
/// the provider: the factory inputs, `self.provide()`, `self.iter()` and code taking `self` as a
/// provider resolve with the scope, so that they get what it adds (its fields, args and modules).
/// Field accesses (`self.field`) and `Self` are the provider's: see `replace_self`.
fn provide_entries_on_struct(
    provide_input_attr: &[&syn::Attribute],
    scope: Option<&ProvideScope>,
) -> Vec<ProvideEntry> {
    let input_provide_outputs = provide_input_attr
        .iter()
        // Validated in `handle_provider`.
        .map(|a| a.parse_args::<TypedFactory>().unwrap())
        .map(|t| {
            let (ty, inputs, value) = (elide_to_prov(&t.ty), t.factory.inputs, t.factory.body);
            let requests = inputs
                .iter()
                .map(|i| {
                    let request = input_request(i.ty.to_token_stream());
                    match scope {
                        Some(s) => replace_self(request, &s.provider_type, None),
                        None => request,
                    }
                })
                .collect::<Vec<_>>();
            let (ty, inputs, value) = match scope {
                None => (
                    ty.to_token_stream(),
                    inputs
                        .iter()
                        .map(ToTokens::to_token_stream)
                        .collect::<Vec<_>>(),
                    value.to_token_stream(),
                ),
                Some(ProvideScope {
                    root_path,
                    provider_type,
                }) => {
                    let provider = Ident::new(SCOPE_PROVIDER, Span::mixed_site());
                    let replace_self_type = |tokens| replace_self(tokens, provider_type, None);
                    let value =
                        replace_self(value.to_token_stream(), provider_type, Some(&provider));
                    (
                        replace_self_type(ty.to_token_stream()),
                        inputs
                            .iter()
                            .map(|i| replace_self_type(i.to_token_stream()))
                            .collect(),
                        quote! {
                            let #provider: &'prov #provider_type = self.#root_path;
                            #value
                        },
                    )
                }
            };
            ProvideEntry {
                ty,
                body: value,
                inputs: inputs.into_iter().zip(requests).collect(),
                lazy: None,
            }
        });
    input_provide_outputs.collect()
}

/// The variable holding the provider in its scopes' struct-level `#[provide]`s, for their field
/// accesses. Prefixed with `_`: unused when the expression doesn't access a field.
const SCOPE_PROVIDER: &str = "__nject_provider";

/// Applies a provider's struct-level `#[provide]` tokens to one of its scopes, where `self` is the
/// scope: `Self` becomes `provider_type` and, with `provider`, `self` in field accesses
/// (`self.field`, `self.0`) becomes that variable holding the provider. A scope's own fields
/// would otherwise shadow the provider's (ex: `self.0`).
///
/// Any other `self` is kept (ex: `self.method()`, `generic(self)`, `self::item`): the scope derefs
/// to the provider. Groups are included (ex: `format!("{}", self.value)`), but not nested `impl`,
/// `trait`, `struct`, `enum`, `union` and `mod` items, which have their own `self` and `Self`.
pub(crate) fn replace_self(
    tokens: proc_macro2::TokenStream,
    provider_type: &proc_macro2::TokenStream,
    provider: Option<&Ident>,
) -> proc_macro2::TokenStream {
    let tokens = tokens.into_iter().collect::<Vec<_>>();
    let mut output = proc_macro2::TokenStream::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = &tokens[index];
        match token {
            TokenTree::Ident(_) if starts_nested_item(&tokens, index) => {
                let end = nested_item_end(&tokens, index);
                output.extend(tokens[index..end].iter().cloned());
                index = end;
                continue;
            }
            TokenTree::Ident(i) if i == "Self" => output.extend(provider_type.clone()),
            TokenTree::Ident(i) if i == "self" => match provider {
                Some(provider) if is_field_access(&tokens[index + 1..]) => {
                    // Errors point at `self` while preserving `mixed_site` hygiene.
                    let mut provider = provider.clone();
                    provider.set_span(provider.span().located_at(i.span()));
                    output.extend([TokenTree::Ident(provider)]);
                }
                _ => output.extend([token.clone()]),
            },
            TokenTree::Group(g) => {
                let stream = replace_self(g.stream(), provider_type, provider);
                let mut group = Group::new(g.delimiter(), stream);
                group.set_span(g.span());
                output.extend([TokenTree::Group(group)]);
            }
            _ => output.extend([token.clone()]),
        }
        index += 1;
    }
    output
}

/// Replaces `self` with `view` (the provider's view at a `#[provide]`, see
/// `nject::__private::View`) where a body uses the provider itself: not in field accesses
/// (`self.field`, `self.0`), which stay the provider's, nor in paths (`self::item`). Nested items
/// are skipped, as in `replace_self`. Returns whether any `self` was replaced: whether the body
/// uses the provider.
fn view_self(tokens: proc_macro2::TokenStream, view: &Ident) -> (proc_macro2::TokenStream, bool) {
    let tokens = tokens.into_iter().collect::<Vec<_>>();
    let (mut output, mut replaced) = (proc_macro2::TokenStream::new(), false);
    let mut index = 0;
    while index < tokens.len() {
        let token = &tokens[index];
        match token {
            TokenTree::Ident(_) if starts_nested_item(&tokens, index) => {
                let end = nested_item_end(&tokens, index);
                output.extend(tokens[index..end].iter().cloned());
                index = end;
                continue;
            }
            TokenTree::Ident(i) if i == "self" => {
                if let Some((call, len)) = view_method_call(&tokens[index + 1..], view) {
                    output.extend(call);
                    (index, replaced) = (index + 1 + len, true);
                    continue;
                }
                if !is_field_access(&tokens[index + 1..]) && !is_path(&tokens[index + 1..]) {
                    // With the span of `self`: errors then point at the expression using it.
                    output.extend([TokenTree::Ident(Ident::new(&view.to_string(), i.span()))]);
                    replaced = true;
                } else {
                    output.extend([token.clone()]);
                }
            }
            TokenTree::Group(g) => {
                let (stream, inner) = view_self(g.stream(), view);
                let mut group = Group::new(g.delimiter(), stream);
                group.set_span(g.span());
                output.extend([TokenTree::Group(group)]);
                replaced |= inner;
            }
            _ => output.extend([token.clone()]),
        }
        index += 1;
    }
    (output, replaced)
}

/// The call of a method of the view on `self` (`self.provide::<T>()`, `self.iter::<T>()`, see
/// `nject::__private::View`), from the tokens after `self`: the call on the view's requests
/// (`View::requests(view).provide::<T>()`, see `nject::__private::Requests`), and the number of
/// tokens it replaces. On the view, which derefs to the provider, a request failing to compile
/// would get rustc's suggestion to call the provider's own method instead, which compiles, skips
/// the checks of the view, and can call the body back at runtime.
fn view_method_call(next: &[TokenTree], view: &Ident) -> Option<(proc_macro2::TokenStream, usize)> {
    let method = match next {
        [TokenTree::Punct(dot), TokenTree::Ident(method), ..]
            if dot.as_char() == '.' && (method == "provide" || method == "iter") =>
        {
            method
        }
        _ => return None,
    };
    // An optional turbofish (`::<T>`), after `.method`.
    let mut end = 2;
    if let [
        TokenTree::Punct(a),
        TokenTree::Punct(b),
        TokenTree::Punct(open),
        ..,
    ] = &next[end..]
        && a.as_char() == ':'
        && a.spacing() == Spacing::Joint
        && b.as_char() == ':'
        && open.as_char() == '<'
    {
        // After `::<`, up to its closing `>` (not the one of a `->` in it).
        let (mut depth, mut index) = (1, end + 3);
        while depth > 0 {
            if let TokenTree::Punct(p) = next.get(index)? {
                let arrow = matches!(&next[index - 1], TokenTree::Punct(q) if q.as_char() == '-' && q.spacing() == Spacing::Joint);
                match p.as_char() {
                    '<' => depth += 1,
                    '>' if !arrow => depth -= 1,
                    _ => {}
                }
            }
            index += 1;
        }
        end = index;
    }
    let args = match next.get(end) {
        Some(TokenTree::Group(g))
            if g.delimiter() == Delimiter::Parenthesis && g.stream().is_empty() =>
        {
            g
        }
        _ => return None,
    };
    let turbofish = next[2..end]
        .iter()
        .cloned()
        .collect::<proc_macro2::TokenStream>();
    // With the span of the method: errors then point at the request.
    let span = method.span();
    let view = Ident::new(&view.to_string(), span);
    let mut call_args = Group::new(Delimiter::Parenthesis, view.into_token_stream());
    call_args.set_span(args.span());
    let call = quote_spanned! {span=> ::nject::__private::View::requests #call_args.#method #turbofish () };
    Some((call, end + 1))
}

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

/// The owner of a provider's or a scope's modules (see `nject::__private::OwnerOf`), with its value
/// from `self`: itself, or with bodies using `self` (`viewed`), its `OwnerView`.
fn owner(viewed: bool, limit: &Ident) -> (proc_macro2::TokenStream, proc_macro2::TokenStream) {
    match viewed {
        true => (
            quote! { ::nject::__private::OwnerView<Self, #limit> },
            quote! { ::nject::__private::OwnerView::<Self, #limit>::of(self) },
        ),
        false => (quote! { Self }, quote! { self }),
    }
}

/// Whether a body of `entries` uses the provider itself, and so gets its view (see `view_self`).
fn entries_use_self(entries: &[ProvideEntry]) -> bool {
    let view = Ident::new("__nject_self", Span::call_site());
    entries.iter().any(|e| view_self(e.body.clone(), &view).1)
}

/// Whether the tokens after `self` make it a path (`self::item`).
fn is_path(next: &[TokenTree]) -> bool {
    matches!(next, [TokenTree::Punct(p), ..] if p.as_char() == ':' && p.spacing() == Spacing::Joint)
}

/// Whether the identifier at `index` starts a nested item. `union` is only a keyword before the
/// declaration of a union (`union Name {` or `union Name<`): it is also a method (ex:
/// `a.union(&self.0)` on sets) or a variable name.
fn starts_nested_item(tokens: &[TokenTree], index: usize) -> bool {
    let TokenTree::Ident(keyword) = &tokens[index] else {
        return false;
    };
    if ["impl", "trait", "struct", "enum", "mod"]
        .iter()
        .any(|k| keyword == k)
    {
        return true;
    }
    keyword == "union"
        && matches!(tokens.get(index + 1), Some(TokenTree::Ident(name)) if name != "as")
        && match tokens.get(index + 2) {
            Some(TokenTree::Group(g)) => g.delimiter() == Delimiter::Brace,
            Some(TokenTree::Punct(p)) => p.as_char() == '<',
            Some(TokenTree::Ident(i)) => i == "where",
            _ => false,
        }
}

/// The end (exclusive) of the nested item starting with the keyword at `start`: after its body
/// (ex: `impl Trait for Type { .. }`), or its `;` (ex: `struct Wrapper(Box<Self>);`).
/// Tracks angle-bracket depth so const-generic blocks like `<const N: usize = { 1 }>` do not
/// end the item early.
fn nested_item_end(tokens: &[TokenTree], start: usize) -> usize {
    let mut angle_depth: usize = 0;
    let mut prev_arrow_lead = false;
    for (offset, token) in tokens[start + 1..].iter().enumerate() {
        match token {
            TokenTree::Punct(p) if p.as_char() == '<' => {
                angle_depth += 1;
                prev_arrow_lead = false;
            }
            TokenTree::Punct(p) if p.as_char() == '>' => {
                if !prev_arrow_lead {
                    angle_depth = angle_depth.saturating_sub(1);
                }
                prev_arrow_lead = false;
            }
            TokenTree::Punct(p)
                if (p.as_char() == '-' || p.as_char() == '=') && p.spacing() == Spacing::Joint =>
            {
                prev_arrow_lead = true;
            }
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace && angle_depth == 0 => {
                return start + 1 + offset + 1;
            }
            TokenTree::Punct(p) if p.as_char() == ';' && angle_depth == 0 => {
                return start + 1 + offset + 1;
            }
            _ => {
                prev_arrow_lead = false;
            }
        }
    }
    tokens.len()
}

/// Whether the tokens following a `self` access one of its fields (`self.field`, `self.0`), rather
/// than calling a method (`self.method(..)`, `self.method::<T>(..)`).
fn is_field_access(next: &[TokenTree]) -> bool {
    match next {
        [TokenTree::Punct(dot), TokenTree::Literal(_), ..] => dot.as_char() == '.',
        [TokenTree::Punct(dot), TokenTree::Ident(_), rest @ ..] if dot.as_char() == '.' => {
            match rest.first() {
                Some(TokenTree::Group(g)) => g.delimiter() != Delimiter::Parenthesis,
                Some(TokenTree::Punct(p)) => !(p.as_char() == ':' && p.spacing() == Spacing::Joint),
                _ => true,
            }
        }
        _ => false,
    }
}

struct GenScopeOuptutInput<'a> {
    visibility: &'a syn::Visibility,
    ident: &'a Ident,
    generic_params: &'a [&'a GenericParam],
    generic_keys: &'a [proc_macro2::TokenStream],
    where_predicates: &'a proc_macro2::TokenStream,
    fields: &'a [&'a Field],
    import_attr_indexes: &'a [usize],
    provide_attrs: &'a [Vec<&'a syn::Attribute>],
    lazy_fields: &'a [Option<LazyField>],
    provide_input_attr: &'a [&'a syn::Attribute],
    scope_input_attr: &'a [&'a syn::Attribute],
}

fn gen_scope_output(
    GenScopeOuptutInput {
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
    }: GenScopeOuptutInput<'_>,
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

    let scope_fields = scope_input_attr
        .iter()
        .map(|a| {
            a.parse_args_with(parse_scope_field).map_err(|e| {
                error::combine(syn::Error::new(a.span(), "Unable to parse scope field."), e)
            })
        })
        .collect::<syn::Result<Vec<_>>>()?;
    for field in &scope_fields {
        for attr in &field.attrs {
            if attr.path().is_ident("import") {
                ensure_path_only_attr(attr, "import")?;
            } else if attr.path().is_ident("arg") {
                ensure_path_only_attr(attr, "arg")?;
            }
        }
    }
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
    for (_, scope_fields) in &grouped_fields {
        let root_imports = import_attr_indexes.iter().map(|i| &fields[*i].ty);
        let scope_imports = scope_fields
            .iter()
            .filter(|f| f.attrs.iter().any(|a| a.path().is_ident("import")))
            .map(|f| &f.ty);
        ensure_unique_imports(root_imports.chain(scope_imports))?;
    }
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
                    last = Some(attr.parse_args::<Factory>().map_err(|e| {
                        error::combine(syn::Error::new(attr.span(), "Unable to parse inject attribute"), e)
                    })?);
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
        })?;
        let (root_modules, own_modules) = modules.split_at(import_attr_indexes.len());
        let distinct_check = distinct_imports_check(own_modules, root_modules);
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
        // A `#[lazy]` field gives its `&T`, rather than a reference to its `Lazy<T>`.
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
        // `covariant_in`) is covariant in it: another only injects itself.
        let scope_lifetime_param = scope_generic_params.iter().copied()
            .filter(|p| matches!(p, GenericParam::Lifetime(l) if l.lifetime.ident == "scope"))
            .collect::<Vec<_>>();
        let covariant = scope_fields.iter().all(|f| covariant_in(&f.ty, &scope_lifetime_param));
        let in_scope = fresh_ident(format_ident!("NjectInScope"), &quote! { #scope_type #where_predicates });
        let shortened = quote! { #scope_ident<'prov, #(#generic_keys),*> };
        let self_injectable_covariant = inject_impl(
            &quote! { #scope_type #where_predicates #in_scope },
            quote! { 'prov, #short, #(#generic_params,)* #in_scope },
            &in_scope.to_token_stream(),
            &quote! { &#short #shortened },
            quote! { 'prov: #short, #in_scope: ::nject::__private::InScope<'prov, #shortened>, #where_predicates },
            quote! { provider.scope() },
        );
        let self_injectable = match covariant {
            true => quote! {
                #[doc(hidden)]
                impl<'prov, #(#scope_generic_params),*> ::nject::__private::InScope<'prov, #shortened> for #scope_type
                    where #where_predicates
                {
                    #[inline]
                    fn scope(&'prov self) -> &'prov #shortened {
                        self
                    }
                }

                #[doc(hidden)]
                #self_injectable_covariant
            },
            false => {
                let names = quote! { #scope_type #where_predicates };
                let self_injectable = inject_impl(
                    &names,
                    quote! { 'prov, #short #(, #scope_generic_params)* },
                    &scope_type,
                    &quote! { &#short #scope_type },
                    quote! { 'prov: #short, #where_predicates },
                    quote! { provider },
                );
                // A body using `self` resolves with a view of the scope (see
                // `nject::__private::View`), which derefs to it.
                let view_injectable = entries_use_self(&provide_entries).then(|| {
                    let own = fresh_ident(format_ident!("NjectOwn"), &names);
                    let position = fresh_ident(format_ident!("NJECT_POSITION"), &names);
                    let view_injectable = inject_impl(
                        &names,
                        quote! { 'prov, #short #(, #scope_generic_params)*, #own, const #position: usize },
                        &quote! { ::nject::__private::View<#scope_type, #own, #position> },
                        &quote! { &#short #scope_type },
                        quote! { 'prov: #short, #where_predicates },
                        quote! { provider },
                    );
                    quote! {
                        #[doc(hidden)]
                        #view_injectable
                    }
                });
                quote! {
                    #[doc(hidden)]
                    #self_injectable
                    #view_injectable
                }
            }
        };
        let scope_methods = gen_methods(&scope_ident, &scope_generic_params, &scope_generic_keys, where_predicates);
        // Its provider owns the modules it imports, the scope its own (see
        // `nject::__private::OwnerOf`).
        let owner_output = (!modules.is_empty()).then(|| {
            let root = quote! { #ident<#(#generic_keys),*> };
            let names = quote! { #root #scope_type #(#scope_generic_params)* #where_predicates };
            let module = fresh_ident(format_ident!("NjectModule"), &names);
            let limit = fresh_ident(format_ident!("NJECT_LIMIT"), &names);
            let root_owner = quote! { ::nject::__private::OwnerOf<'prov, #module> };
            let (own, own_value) = owner(entries_use_self(&provide_entries), &limit);
            let impl_owner = |owner: proc_macro2::TokenStream, predicates: proc_macro2::TokenStream, value: proc_macro2::TokenStream| quote! {
                #[doc(hidden)]
                impl<'prov, #(#scope_generic_params,)* #module, const #limit: usize> ::nject::__private::OwnerOf<'prov, #module, #limit> for #scope_type
                    where #predicates #where_predicates
                {
                    type Owner = #owner;

                    #[inline(always)]
                    fn owner(&'prov self) -> &'prov Self::Owner {
                        #value
                    }
                }
            };
            // Known without looking the module up when only one of them imports modules.
            match (root_modules.is_empty(), own_modules.is_empty()) {
                (false, true) => impl_owner(
                    quote! { <#root as #root_owner>::Owner },
                    quote! { #root: #root_owner, },
                    quote! { <#root as #root_owner>::owner(self.#root_path) },
                ),
                (true, false) => impl_owner(own, quote! {}, own_value),
                _ => {
                    let found = quote! { <#root as ::nject::__private::ImportsModuleKey<#module>>::Found };
                    let pick = quote! { ::nject::__private::ScopeOwner<'prov, #module, #own, #root> };
                    impl_owner(
                        quote! { <#found as #pick>::Owner },
                        quote! { #root: ::nject::__private::ImportsModuleKey<#module>, #found: #pick, },
                        quote! { <#found as #pick>::owner(#own_value, self.#root_path) },
                    )
                }
            }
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
                let inputs = factories[i].iter().flat_map(|f| &f.inputs).map(|input| &input.ty);
                match &partial {
                    Some(partial) if layered[i] => {
                        let partial_ty = partial.ty(&borrow.to_token_stream(), &quote! { 'scope }, &quote! { Self }, i);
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
            #distinct_check
            #provide_outputs
            #owner_output
            #self_injectable
        })
    }).collect::<syn::Result<Vec<_>>>()?;
    Ok(quote! {#(#scope_outputs)* #(#provide_errors)*})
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

#[cfg(test)]
mod tests {
    use super::replace_self;
    use proc_macro2::Span;
    use quote::quote;
    use syn::Ident;

    #[test]
    fn replace_self_skips_nested_items_with_const_blocks_unions_and_mods() {
        let provider = Ident::new("__nject_provider", Span::call_site());
        let provider_ty = quote! { Root };
        let input = quote! {
            struct Helper<const N: usize = { 1 }> { x: Option<Box<Self>> }
            union U { a: u8 }
            impl U { fn make() -> Self { Self { a: 0 } } }
            mod inner { pub fn f() -> u8 { self::g() } fn g() -> u8 { 1 } }
            self.0
        };
        let out = replace_self(input, &provider_ty, Some(&provider)).to_string();
        assert!(!out.contains("Root"), "{out}");
        assert!(out.contains("Option < Box < Self >>"), "{out}");
        assert!(out.contains("fn make () -> Self"), "{out}");
        assert!(out.contains("self :: g"), "{out}");
        assert!(out.contains("__nject_provider . 0"), "{out}");
    }

    #[test]
    fn replace_self_only_skips_union_declarations() {
        let provider = Ident::new("__nject_provider", Span::call_site());
        let provider_ty = quote! { Root };
        let input = quote! {
            let union = a.union(&self.0);
            let size = union as usize + self.1;
            union U<T> { a: Self }
            union V where T: Copy { a: Self }
            self.2
        };
        let out = replace_self(input, &provider_ty, Some(&provider)).to_string();
        assert!(out.contains("union (& __nject_provider . 0)"), "{out}");
        assert!(out.contains("+ __nject_provider . 1"), "{out}");
        assert!(out.contains("union U < T > { a : Self }"), "{out}");
        assert!(out.contains("union V where T : Copy { a : Self }"), "{out}");
        assert!(out.contains("__nject_provider . 2"), "{out}");
    }
}
