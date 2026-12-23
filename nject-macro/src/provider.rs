use crate::core::{
    DeriveInput, FactoryExpr, FieldFactoryExpr, InjectExpr, MODULE_BUNDLE, all_check, at_borrow,
    borrow_fn, collection::group_by, dedup_bounds, elide_to, elide_to_prov, ensure_path_only_attr,
    error, fresh_ident, input_binding, input_bound, lint_attrs, reject_all_of_output,
    shorten_shared_ref, type_key::written_key,
};
use crate::lazy::{LazyField, ensure_single_owner, uninit};
use proc_macro2::{Delimiter, Group, Spacing, Span, TokenTree};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::{
    Expr, Field, GenericParam, Ident, Lifetime, LifetimeParam, PatType, Token, Type,
    ext::IdentExt,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
    spanned::Spanned,
};

enum ProvideStructInput {
    TypeExpr(Type, Box<Expr>),
    TypeExprFact(Type, Vec<PatType>, Box<Expr>),
}
impl Parse for ProvideStructInput {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        // Elided lifetimes borrow the provider (`&str` is `&'prov str`).
        let parsed_type = elide_to_prov(&input.parse()?);
        input.parse::<Token![,]>()?;
        if input.peek(Token![|]) {
            let expr = FactoryExpr::parse(input)?;
            Ok(Self::TypeExprFact(parsed_type, expr.inputs, expr.body))
        } else {
            Ok(Self::TypeExpr(parsed_type, input.parse()?))
        }
    }
}

type ProvideFieldInput = FieldFactoryExpr;

pub(crate) fn handle_provider(input: &DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    input.ensure_struct("provider", None)?;
    let ident = &input.ident;
    let fields = input.fields().iter().collect::<Vec<_>>();
    let generic_keys = input.generic_keys();
    let generic_params = input.generic_params();
    let where_predicates = match &input.generics.where_clause {
        Some(w) => {
            let predicates = &w.predicates;
            quote! { #predicates }
        }
        None => quote! {},
    };
    let import_attr_indexes = fields
        .iter()
        .enumerate()
        .filter_map(|(i, f)| {
            f.attrs
                .iter()
                .rfind(|a| a.path().is_ident("import"))
                .map(|_| i)
        })
        .collect::<Vec<_>>();
    for field in &fields {
        for attr in field.attrs.iter().filter(|a| a.path().is_ident("import")) {
            ensure_path_only_attr(attr, "import")?;
        }
    }
    // A shared reference is provided for any shorter lifetime (see `shorten_shared_ref`).
    let short = {
        let out = fresh_ident(format_ident!("nject_out"), &input.to_token_stream());
        Lifetime::new(&format!("'{out}"), Span::call_site())
    };
    let provide_attr_indexes = fields
        .iter()
        .enumerate()
        .filter_map(|(i, f)| {
            let attrs = f
                .attrs
                .iter()
                .filter(|a| a.path().is_ident("provide"))
                .collect::<Vec<_>>();
            if attrs.is_empty() {
                None
            } else {
                Some((i, attrs))
            }
        })
        .collect::<Vec<_>>();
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
    crate::core::validate_attrs::<ProvideFieldInput>(
        provide_attr_indexes
            .iter()
            .flat_map(|(_, attrs)| attrs.iter().copied())
            .filter(|a| !matches!(a.meta, syn::Meta::Path(_))),
        "provide",
    )?;
    crate::core::validate_attrs::<ProvideStructInput>(
        provide_input_attr.iter().copied(),
        "provide",
    )?;
    for attr in &provide_input_attr {
        if let ProvideStructInput::TypeExprFact(ty, inputs, _) = attr.parse_args()? {
            reject_all_of_output(&inputs, &ty)?;
        }
    }

    ensure_unique_imports(import_attr_indexes.iter().map(|i| &fields[*i].ty))?;
    let lazies = LazyField::all(fields.iter().copied())?;
    ensure_single_owner(&input.attrs, &fields, MODULE_BUNDLE)?;

    let fields_path_prefix = quote! {};
    // The struct's lint attributes, for the impls that the import chain generates.
    let lint_attrs = lint_attrs(input);
    let lint_attrs = quote! { #(#lint_attrs)* };
    // The `#[provide]`s in the order they are written: on the struct, then on the fields.
    let mut provides = ProvideSources::default();
    let input_provide_outputs = gen_providers_for_provide_attr_on_struct(
        &mut provides,
        ident,
        &generic_params,
        &generic_keys,
        &where_predicates,
        &provide_input_attr,
        None,
        &short,
    );
    let provide_outputs = gen_providers_for_provide_attr_on_fields(
        &mut provides,
        ident,
        &generic_params,
        &generic_keys,
        &where_predicates,
        &fields_path_prefix,
        &fields,
        &provide_attr_indexes,
        LazySources::Owner(&lazies),
        &short,
    );
    let import_outputs = gen_imports_for_import_attr(
        &lint_attrs,
        ident,
        &generic_params,
        &generic_keys,
        &where_predicates,
        &fields_path_prefix,
        &fields,
        &import_attr_indexes,
        &provides,
    )?;
    let input_checks = match scope_attr.is_empty() {
        true => gen_factory_input_checks(
            ident,
            &generic_params,
            &generic_keys,
            &where_predicates,
            &provide_input_attr,
        ),
        false => quote! {},
    };
    // An invalid scope is reported alone: the provider is still generated, rather than its
    // fallback, so that its uses add no misleading errors.
    let scope_output = gen_scope_output(GenScopeOuptutInput {
        visibility: &input.vis,
        ident,
        generic_params: &generic_params,
        generic_keys: &generic_keys,
        where_predicates: &where_predicates,
        fields: &fields,
        import_attr_indexes: &import_attr_indexes,
        provide_attr_indexes: &provide_attr_indexes,
        provide_input_attr: &provide_input_attr,
        scope_input_attr: &scope_attr,
        lazies: &lazies,
        short: &short,
        lint_attrs: &lint_attrs,
    })
    .unwrap_or_else(|e| e.to_compile_error());

    let core_output = gen_provider_core(input);
    Ok(quote! {
        #core_output
        #(#import_outputs)*
        #(#provide_outputs)*
        #(#input_provide_outputs)*
        #input_checks

        #scope_output
    })
}

/// What a provider gets whatever its attributes: the values of injectable types and its
/// `provide` and `iter` methods. Also generated when its attributes are invalid, so that its
/// uses don't add misleading errors (ex: no method named `provide`).
pub(crate) fn gen_provider_core(input: &DeriveInput) -> proc_macro2::TokenStream {
    let ident = &input.ident;
    let generic_keys = input.generic_keys();
    let generic_params = input.generic_params();
    let where_predicates = match &input.generics.where_clause {
        Some(w) => {
            let predicates = &w.predicates;
            quote! { #predicates }
        }
        None => quote! {},
    };
    // The requested type: a param of the generated impls, named unlike the struct's params.
    let requested = fresh_ident(format_ident!("Njecty"), &input.to_token_stream());
    let messaging = gen_messaging(ident, &generic_params, &generic_keys, &where_predicates);
    quote! {
        impl<'prov, #(#generic_params,)*#requested> ::nject::Provider<'prov, #requested> for #ident<#(#generic_keys),*>
        where #requested: ::nject::Injectable<'prov, #ident<#(#generic_keys),*>>, #where_predicates
        {
            #[inline]
            fn provide(&'prov self) -> #requested {
                #requested::inject(self)
            }
        }

        impl<'prov, #(#generic_params,)*#requested> ::nject::Provider<'prov, &'prov dyn ::nject::Provider<'prov, #requested>> for #ident<#(#generic_keys),*>
        where Self: ::nject::Provider<'prov, #requested>, #where_predicates
        {
            #[inline]
            fn provide(&'prov self) -> &'prov dyn ::nject::Provider<'prov, #requested> {
                self
            }
        }

        impl<#(#generic_params),*> #ident<#(#generic_keys),*>
        where #where_predicates
        {
            /// Provides a value of type `Njecty`.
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
            /// Iterates over the values of type `Njecty` exported by the imported modules, in import
            /// order, then over those given by the `#[provide]` attributes, in the order they are
            /// written. In a scope, the scope's modules come after its provider's modules, and its
            /// fields and `#[provide]`s after its provider's `#[provide]`s. The last value is the
            /// one `provide` returns.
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

        #messaging
    }
}

/// The `send` and `send_now` methods of a provider or scope, with the `messaging` feature.
#[cfg(feature = "messaging")]
fn gen_messaging(
    ident: &Ident,
    generic_params: &[&GenericParam],
    generic_keys: &[proc_macro2::TokenStream],
    where_predicates: &proc_macro2::TokenStream,
) -> proc_macro2::TokenStream {
    let message = fresh_ident(
        format_ident!("NjectMessage"),
        &quote! { #(#generic_params)* },
    );
    let handler = quote! { <#message as ::nject::Message>::Handler<'prov> };
    quote! {
        impl<#(#generic_params),*> #ident<#(#generic_keys),*>
        where #where_predicates
        {
            /// Sends a message to its handler, the `async fn` marked `#[handler]` that takes it
            /// first: creates the function's other arguments, its dependencies, then returns its
            /// future. See `send_now` for a function that isn't async.
            ///
            /// Generic code can require the provider to handle a message `M` with two bounds:
            /// `Self: nject::Provider<'prov, <M as nject::Message>::Handler<'prov>>`, and
            /// `<M as nject::Message>::Handler<'prov>: nject::Handler<M>`.
            #[inline]
            pub fn send<'prov, #message>(
                &'prov self,
                message: #message,
            ) -> impl ::core::future::Future<Output = <#handler as ::nject::Handler<#message>>::Output>
                + use<'prov, #(#generic_keys,)* #message>
            where
                #message: ::nject::Message,
                #handler: ::nject::Handler<#message>,
                Self: ::nject::Provider<'prov, #handler>,
            {
                let handler = <Self as ::nject::Provider<'prov, #handler>>::provide(self);
                ::nject::Handler::handle(handler, message)
            }

            /// Sends a message to its handler, the function marked `#[handler]` that takes it
            /// first: creates the function's other arguments, its dependencies, then calls it, and
            /// returns what it returns. See `send` for an `async fn`.
            ///
            /// Generic code can require the provider to handle a message `M` with two bounds:
            /// `Self: nject::Provider<'prov, <M as nject::Message>::Handler<'prov>>`, and
            /// `<M as nject::Message>::Handler<'prov>: nject::HandlerNow<M>`.
            #[inline]
            pub fn send_now<'prov, #message>(
                &'prov self,
                message: #message,
            ) -> <#handler as ::nject::HandlerNow<#message>>::Output
            where
                #message: ::nject::Message,
                #handler: ::nject::HandlerNow<#message>,
                Self: ::nject::Provider<'prov, #handler>,
            {
                let handler = <Self as ::nject::Provider<'prov, #handler>>::provide(self);
                ::nject::HandlerNow::handle_now(handler, message)
            }
        }
    }
}

/// Without the `messaging` feature, providers get neither `send` nor `send_now`.
#[cfg(not(feature = "messaging"))]
fn gen_messaging(
    _: &Ident,
    _: &[&GenericParam],
    _: &[proc_macro2::TokenStream],
    _: &proc_macro2::TokenStream,
) -> proc_macro2::TokenStream {
    quote! {}
}

#[allow(clippy::too_many_arguments)]
fn gen_imports_for_import_attr(
    lint_attrs: &proc_macro2::TokenStream,
    ident: &Ident,
    generic_params: &[&GenericParam],
    generic_keys: &[proc_macro2::TokenStream],
    where_predicates: &proc_macro2::TokenStream,
    fields_path_prefix: &proc_macro2::TokenStream,
    fields: &[&Field],
    import_attr_indexes: &[usize],
    provides: &ProvideSources,
) -> syn::Result<Vec<proc_macro2::TokenStream>> {
    let imported_modules: Vec<_> = import_attr_indexes
        .iter()
        .map(|i| {
            let field = fields[*i];
            let ty = &field.ty;
            let index = syn::Index::from(*i);
            let field_key = match &field.ident {
                Some(i) => quote! { #i },
                None => quote! { #index },
            };
            (field_key, field, ty)
        })
        .collect();

    // Generate Import<Module> impls
    let import_impl_outputs: Vec<proc_macro2::TokenStream> = imported_modules
        .iter()
        .map(|(field_key, _field, ty)| {
            let ty_output = match ty {
                Type::Reference(r) => {
                    let inner_ty = &r.elem;
                    quote! { #inner_ty }
                }
                _ => quote! { #ty },
            };
            let provider_type = quote! { #ident<#(#generic_keys),*> };
            let owner = gen_owner_of(ty, generic_params, &provider_type, where_predicates, &provider_type, &quote! { self });
            quote! {

                impl<#(#generic_params),*> ::nject::Import<#ty_output> for #ident<#(#generic_keys),*>
                    where #where_predicates
                {
                    #[inline]
                    fn reference(&self) -> & #ty_output {
                        &self.#fields_path_prefix #field_key
                    }
                }

                #owner
            }
        })
        .collect();

    // Generate chain invocation for the macro-based system
    let chain_output = gen_chain_invocation(
        lint_attrs,
        ident,
        generic_params,
        generic_keys,
        where_predicates,
        fields_path_prefix,
        fields,
        import_attr_indexes,
        provides,
    )?;

    let mut outputs = import_impl_outputs;
    if let Some(chain) = chain_output {
        outputs.push(chain);
    }
    Ok(outputs)
}

/// The `nject::OwnerOf` impl of a provider (`provider_type`) for a module it imports as `ty`:
/// `owner` (of type `owner_type`) creates the module's `#[lazy]` values. Only for a module imported
/// by value: a module imported by reference may be shared by other providers.
fn gen_owner_of(
    ty: &Type,
    generic_params: &[&GenericParam],
    provider_type: &proc_macro2::TokenStream,
    where_predicates: &proc_macro2::TokenStream,
    owner_type: &proc_macro2::TokenStream,
    owner: &proc_macro2::TokenStream,
) -> proc_macro2::TokenStream {
    if let Type::Reference(_) = ty {
        return quote! {};
    }
    quote! {
        impl<'prov, #(#generic_params),*> ::nject::OwnerOf<'prov, #ty> for #provider_type
            where #where_predicates
        {
            type Owner = #owner_type;
            #[inline]
            fn owner(&'prov self) -> &'prov #owner_type {
                #owner
            }
        }
    }
}

/// Fails if a module is imported twice (ex: `#[import] A` and `#[import] &'a A`), which would
/// otherwise fail with conflicting implementations of `nject::Import<A>`. Different generic args
/// are different modules (ex: `Module<u8>` and `Module<u16>`). Modules imported through
/// different paths can't be told apart: they fail with conflicting implementations.
fn ensure_unique_imports<'a>(types: impl IntoIterator<Item = &'a Type>) -> syn::Result<()> {
    let mut imported = Vec::new();
    for ty in types {
        let module = match ty {
            Type::Reference(r) => &*r.elem,
            _ => ty,
        };
        let key = written_key(module);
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

/// Generate the chain invocation that starts the module macro chain (see `gen_chain_start`).
#[allow(clippy::too_many_arguments)]
fn gen_chain_invocation(
    lint_attrs: &proc_macro2::TokenStream,
    ident: &Ident,
    generic_params: &[&GenericParam],
    generic_keys: &[proc_macro2::TokenStream],
    where_predicates: &proc_macro2::TokenStream,
    fields_path_prefix: &proc_macro2::TokenStream,
    fields: &[&Field],
    import_attr_indexes: &[usize],
    provides: &ProvideSources,
) -> syn::Result<Option<proc_macro2::TokenStream>> {
    // Build the list of module info for the chain
    let module_infos: Vec<_> = import_attr_indexes
        .iter()
        .map(|i| {
            let field = fields[*i];
            let ty = &field.ty;
            let index = syn::Index::from(*i);
            let field_key = match &field.ident {
                Some(ident) => quote! { #ident },
                None => quote! { #index },
            };

            // Extract the module path and compute the macro path
            let (macro_path, module_ty, module_args) = extract_module_macro_path(ty)?;

            Ok((macro_path, field_key, module_ty, module_args))
        })
        .collect::<syn::Result<Vec<_>>>()?;

    let provider_generics = quote! { #(#generic_params),* };
    let provider_type = quote! { #ident<#(#generic_keys),*> };
    Ok(gen_chain_start(
        &module_infos,
        provides,
        &provider_generics,
        &provider_type,
        where_predicates,
        fields_path_prefix,
        lint_attrs,
    ))
}

/// (macro path, field key, module type, module generic args) of an imported module.
type ChainModuleInfo = (
    proc_macro2::TokenStream,
    proc_macro2::TokenStream,
    proc_macro2::TokenStream,
    proc_macro2::TokenStream,
);

/// Calls the macro of the first imported module, which collects its exports and calls the
/// macro of the next one, and so on. `nject::__nject_finalize_imports`, last in the `next` list,
/// then generates the provider's impls for all the exports and `provides`, with the provider's
/// `lint_attrs`: attributes on a macro call don't apply to the items it expands to. Without
/// imports, it is called directly for the `provides`.
fn gen_chain_start(
    module_infos: &[ChainModuleInfo],
    provides: &ProvideSources,
    provider_generics: &proc_macro2::TokenStream,
    provider_type: &proc_macro2::TokenStream,
    where_predicates: &proc_macro2::TokenStream,
    fields_prefix: &proc_macro2::TokenStream,
    lint_attrs: &proc_macro2::TokenStream,
) -> Option<proc_macro2::TokenStream> {
    if module_infos.is_empty() && provides.0.is_empty() {
        return None;
    }
    let finalize = (
        quote! { ::nject::__nject_finalize_imports },
        quote! {},
        quote! {},
        quote! {},
    );
    let mut chain = module_infos.iter().chain([&finalize]);
    let (first_macro_path, first_field_key, first_module_ty, first_module_args) =
        chain.next().unwrap();
    let next_entries = chain.map(|(macro_path, field_key, module_ty, module_args)| {
        quote! { (#macro_path, [#field_key], [#module_ty], [#module_args]) }
    });
    let provides = &provides.0;

    Some(quote! {
        #first_macro_path! {
            @nject_collect
            next = [#(#next_entries),*],
            field = [#first_field_key],
            module_ty = [#first_module_ty],
            module_args = [#first_module_args],
            exports = [],
            provider_generics = [#provider_generics],
            provider_type = [#provider_type],
            where_clause = [#where_predicates],
            fields_prefix = [#fields_prefix],
            attrs = [#lint_attrs],
            provides = [#(#provides)*],
        }
    })
}

/// (macro path, module type, module generic args)
type ModuleMacroInfo = (
    proc_macro2::TokenStream,
    proc_macro2::TokenStream,
    proc_macro2::TokenStream,
);

/// Extract the macro path, the module type and its generic args from an import type.
///
/// The `#[module]` macro re-imports its `macro_rules!` under the struct's own name (in the
/// macro namespace), so the macro path is simply the type path without generic args:
/// `crate::sub::Module<T>` → `crate::sub::Module!`. This follows `use` re-exports and
/// renames, in this crate or in external ones. References are stripped: `&'a Module`
/// yields the module type `Module`.
pub(crate) fn extract_module_macro_path(ty: &Type) -> syn::Result<ModuleMacroInfo> {
    let path = match ty {
        Type::Path(p) => &p.path,
        Type::Reference(r) => match &*r.elem {
            Type::Path(p) => &p.path,
            _ => {
                return Err(syn::Error::new_spanned(
                    ty,
                    "Unsupported import type: expected a path type",
                ));
            }
        },
        _ => {
            return Err(syn::Error::new_spanned(
                ty,
                "Unsupported import type: expected a path type",
            ));
        }
    };

    let Some(last_segment) = path.segments.last() else {
        return Err(syn::Error::new_spanned(ty, "Empty path for import type"));
    };
    let module_args = match &last_segment.arguments {
        syn::PathArguments::AngleBracketed(args) => {
            let args_iter = &args.args;
            quote! { #args_iter }
        }
        _ => quote! {},
    };
    // The macro lives in the macro namespace under the same path as the struct.
    let mut macro_path = path.clone();
    macro_path.segments.last_mut().unwrap().arguments = syn::PathArguments::None;
    let macro_path = quote! { #macro_path };
    let module_ty = quote! { #path };
    Ok((macro_path, module_ty, module_args))
}

struct GenUnifiedScopeImportsInput<'a> {
    lint_attrs: &'a proc_macro2::TokenStream,
    scope_ident: &'a Ident,
    scope_generic_params: &'a [&'a GenericParam],
    scope_generic_keys: &'a [proc_macro2::TokenStream],
    where_predicates: &'a proc_macro2::TokenStream,
    root_path: &'a syn::Index,
    root_fields: &'a [&'a Field],
    root_import_attr_indexes: &'a [usize],
    scope_fields: &'a [&'a Field],
    scope_import_field_indexes: &'a [usize],
    provides: &'a ProvideSources,
    /// The provider's type.
    root_type: &'a proc_macro2::TokenStream,
}

/// Generate unified imports for a scope that combines both root's imports and scope's own imports
/// into a single chain invocation, with all the `#[provide]`s of the scope. This ensures that
/// Provider<T> and Iterable<T> impls are properly merged when several sources give the same type.
fn gen_unified_scope_imports(
    GenUnifiedScopeImportsInput {
        lint_attrs,
        scope_ident,
        scope_generic_params,
        scope_generic_keys,
        where_predicates,
        root_path,
        root_fields,
        root_import_attr_indexes,
        scope_fields,
        scope_import_field_indexes,
        provides,
        root_type,
    }: GenUnifiedScopeImportsInput<'_>,
) -> syn::Result<Vec<proc_macro2::TokenStream>> {
    // Build Import<Module> impls for root's modules (accessed via root reference)
    let root_import_impls: Vec<proc_macro2::TokenStream> = root_import_attr_indexes
        .iter()
        .map(|i| {
            let field = root_fields[*i];
            let ty = &field.ty;
            let index = syn::Index::from(*i);
            let field_key = match &field.ident {
                Some(ident) => quote! { #ident },
                None => quote! { #index },
            };
            let ty_output = match ty {
                Type::Reference(r) => {
                    let inner_ty = &r.elem;
                    quote! { #inner_ty }
                }
                _ => quote! { #ty },
            };
            // The provider owns its modules, also in its scopes.
            let scope_type = quote! { #scope_ident<#(#scope_generic_keys),*> };
            let owner = gen_owner_of(ty, scope_generic_params, &scope_type, where_predicates, root_type, &quote! { self.#root_path });
            quote! {
                impl<#(#scope_generic_params),*> ::nject::Import<#ty_output> for #scope_ident<#(#scope_generic_keys),*>
                    where #where_predicates
                {
                    #[inline]
                    fn reference(&self) -> & #ty_output {
                        &self.#root_path.#field_key
                    }
                }

                #owner
            }
        })
        .collect();

    // Build Import<Module> impls for scope's own modules (direct fields)
    let scope_import_impls: Vec<proc_macro2::TokenStream> = scope_import_field_indexes
        .iter()
        .map(|i| {
            let field = scope_fields[*i];
            let ty = &field.ty;
            let index = syn::Index::from(*i);
            let ty_output = match ty {
                Type::Reference(r) => {
                    let inner_ty = &r.elem;
                    quote! { #inner_ty }
                }
                _ => quote! { #ty },
            };
            let scope_type = quote! { #scope_ident<#(#scope_generic_keys),*> };
            let owner = gen_owner_of(ty, scope_generic_params, &scope_type, where_predicates, &scope_type, &quote! { self });
            quote! {
                impl<#(#scope_generic_params),*> ::nject::Import<#ty_output> for #scope_ident<#(#scope_generic_keys),*>
                    where #where_predicates
                {
                    #[inline]
                    fn reference(&self) -> & #ty_output {
                        &self.#index
                    }
                }

                #owner
            }
        })
        .collect();

    // Build unified module info for the chain (both root and scope modules combined)
    let mut all_module_infos: Vec<ChainModuleInfo> = Vec::new();

    // Root's modules: accessed via self.{root_path}.{field_key}
    for i in root_import_attr_indexes {
        let field = root_fields[*i];
        let ty = &field.ty;
        let index = syn::Index::from(*i);
        let field_key = match &field.ident {
            Some(ident) => quote! { #root_path.#ident },
            None => quote! { #root_path.#index },
        };
        let (macro_path, module_ty, module_args) = extract_module_macro_path(ty)?;
        all_module_infos.push((macro_path, field_key, module_ty, module_args));
    }

    // Scope's own modules: accessed via self.{scope_field_index}
    for i in scope_import_field_indexes {
        let field = scope_fields[*i];
        let ty = &field.ty;
        let index = syn::Index::from(*i);
        let field_key = quote! { #index };
        let (macro_path, module_ty, module_args) = extract_module_macro_path(ty)?;
        all_module_infos.push((macro_path, field_key, module_ty, module_args));
    }

    let mut outputs = Vec::new();
    outputs.extend(root_import_impls);
    outputs.extend(scope_import_impls);

    // Generate the unified chain invocation if there are any imports. Empty fields prefix: each
    // field key holds its full path.
    let provider_generics = quote! { #(#scope_generic_params),* };
    let provider_type = quote! { #scope_ident<#(#scope_generic_keys),*> };
    outputs.extend(gen_chain_start(
        &all_module_infos,
        provides,
        &provider_generics,
        &provider_type,
        where_predicates,
        &quote! {},
        lint_attrs,
    ));

    Ok(outputs)
}

/// The `#[provide]`s of a provider or scope, in the order they are written, for
/// `nject::__nject_finalize_imports` (see `finalize::ProvideEntry`): it implements `Provider` for
/// the last source of each type, and `Iterable` over all of them. Each `#[provide]` implements
/// `nject::ProvideAt` with its position in this list.
#[derive(Default)]
struct ProvideSources(Vec<proc_macro2::TokenStream>);

impl ProvideSources {
    /// Adds a `#[provide]` of its written type `ty`, and returns its index.
    fn push(&mut self, ty: &proc_macro2::TokenStream) -> proc_macro2::Literal {
        let index = proc_macro2::Literal::usize_unsuffixed(self.0.len());
        self.0.push(quote! { { index = [#index], ty = [#ty] } });
        index
    }
}

/// The `nject::ProvideAt` impl of a `#[provide]` giving `ty`. A shared reference is given for any
/// shorter lifetime (see `shorten_shared_ref`).
fn gen_provide_at(
    sources: &mut ProvideSources,
    provider_type: &proc_macro2::TokenStream,
    generic_params: &[&GenericParam],
    bounds: proc_macro2::TokenStream,
    ty: proc_macro2::TokenStream,
    body: proc_macro2::TokenStream,
    short: &Lifetime,
) -> proc_macro2::TokenStream {
    let index = sources.push(&ty);
    let (short_param, outlives, ty, body) = match syn::parse2::<Type>(ty.clone()) {
        Ok(parsed) => shorten_shared_ref(&parsed, body, short),
        Err(_) => (quote! {}, quote! {}, ty, body),
    };
    quote! {
        impl<'prov, #short_param #(#generic_params),*> ::nject::ProvideAt<'prov, #index, #ty> for #provider_type
            where #outlives #bounds
        {
            #[inline]
            fn provide_at(&'prov self) -> #ty {
               #body
            }
        }
    }
}

/// How the `#[lazy]` fields of a struct give their values (see `crate::lazy`).
#[derive(Clone, Copy)]
enum LazySources<'a> {
    /// On the struct owning them (a provider, or a scope for its own fields): it creates them.
    Owner(&'a [Option<LazyField>]),
    /// The provider's fields, on one of its scopes: the provider creates them, from its own
    /// dependencies, and the scope gets the same value. `provider_type` names the provider.
    Provider {
        lazies: &'a [Option<LazyField>],
        root_path: &'a syn::Index,
        provider_type: &'a proc_macro2::TokenStream,
    },
}

/// The `nject::ProvideAt` impls of the fields' `#[provide]`s and `#[lazy]` values, in the order of
/// the fields: a field's `#[provide]`s, then its value if it is `#[lazy]`.
#[allow(clippy::too_many_arguments)]
fn gen_providers_for_provide_attr_on_fields(
    sources: &mut ProvideSources,
    ident: &Ident,
    generic_params: &[&GenericParam],
    generic_keys: &[proc_macro2::TokenStream],
    where_predicates: &proc_macro2::TokenStream,
    fields_path_prefix: &proc_macro2::TokenStream,
    fields: &[&Field],
    provide_attr_indexes: &[(usize, Vec<&syn::Attribute>)],
    lazy_sources: LazySources,
    short: &Lifetime,
) -> Vec<proc_macro2::TokenStream> {
    let provider_type = quote! { #ident<#(#generic_keys),*> };
    let lazies = match lazy_sources {
        LazySources::Owner(lazies) | LazySources::Provider { lazies, .. } => lazies,
    };
    let mut outputs = Vec::new();
    for (i, field) in fields.iter().enumerate() {
        let index = syn::Index::from(i);
        let field_key = match &field.ident {
            Some(i) => quote! { #i },
            None => quote! { #index },
        };
        let attrs = provide_attr_indexes
            .iter()
            .find(|(j, _)| *j == i)
            .map_or(&[][..], |(_, attrs)| attrs);
        for a in attrs {
            let (ty, body) = FieldFactoryExpr::of(a)
                .field_value(&field.ty, quote! { self.#fields_path_prefix #field_key });
            outputs.push(gen_provide_at(
                sources,
                &provider_type,
                generic_params,
                where_predicates.clone(),
                ty,
                body,
                short,
            ));
        }
        let Some(lazy) = lazies.get(i).and_then(Option::as_ref) else {
            continue;
        };
        let (ty, bounds, body) = match lazy_sources {
            LazySources::Owner(_) => {
                let cache = quote! { self.#fields_path_prefix #field_key };
                let owner_bounds = lazy.owner_bounds(&quote! { Self });
                (
                    lazy.output().to_token_stream(),
                    quote! { #(#owner_bounds)* #where_predicates },
                    lazy.value(&cache, &quote! { self }, &provider_type),
                )
            }
            LazySources::Provider {
                root_path,
                provider_type: root_type,
                ..
            } => {
                // The provider's impl has the same position: its scopes list its sources first,
                // in the same order.
                let position = proc_macro2::Literal::usize_unsuffixed(sources.0.len());
                let ty = replace_self(lazy.output().to_token_stream(), root_type, None);
                // The scope borrows the provider, which outlives the borrow: the bound states it,
                // for `&'prov T` to be valid when `T` has the provider's lifetimes.
                (
                    ty.clone(),
                    quote! { #root_type: 'prov + ::nject::ProvideAt<'prov, #position, #ty>, #where_predicates },
                    quote! { <#root_type as ::nject::ProvideAt<'prov, #position, #ty>>::provide_at(self.#root_path) },
                )
            }
        };
        outputs.push(gen_provide_at(
            sources,
            &provider_type,
            generic_params,
            bounds,
            ty,
            body,
            short,
        ));
    }
    outputs
}

/// A scope receiving the struct-level `#[provide]`s of its provider.
struct ProvideScope<'a> {
    /// The scope's field referencing the provider.
    root_path: &'a syn::Index,
    /// The provider's type, usable in expressions (ex: `Root::<'a, T>`).
    provider_type: proc_macro2::TokenStream,
}

/// The `nject::ProvideAt` impls of the struct-level `#[provide]`s, for the provider or, with
/// `scope`, one of its scopes.
///
/// The attributes are written for the provider. In a scope, `self` is the scope, which derefs to
/// the provider: the factory inputs, `self.provide()`, `self.iter()` and code taking `self` as a
/// provider resolve with the scope, so that they get what it adds (its fields, args and modules).
/// Field accesses (`self.field`) and `Self` are the provider's: see `replace_self`.
///
/// The impls require the provider to give the factory inputs: a provider's `#[provide]` then works
/// in its scopes with inputs that only the scopes give, and a factory requiring its own output
/// (ex: through an injectable type) fails to compile, rather than to run.
#[allow(clippy::too_many_arguments)]
fn gen_providers_for_provide_attr_on_struct(
    sources: &mut ProvideSources,
    ident: &Ident,
    generic_params: &[&GenericParam],
    generic_keys: &[proc_macro2::TokenStream],
    where_predicates: &proc_macro2::TokenStream,
    provide_input_attr: &[&syn::Attribute],
    scope: Option<&ProvideScope>,
    short: &Lifetime,
) -> Vec<proc_macro2::TokenStream> {
    let provider_type = quote! { #ident<#(#generic_keys),*> };
    provide_input_attr
        .iter()
        // Validated in `handle_provider`.
        .map(|a| a.parse_args::<ProvideStructInput>().unwrap())
        .map(|t| {
            let (ty, inputs, value) = match t {
                ProvideStructInput::TypeExpr(t, v) => (t, vec![], v),
                ProvideStructInput::TypeExprFact(t, i, v) => (t, i, v),
            };
            let (ty, inputs, value) = match scope {
                None => (ty.to_token_stream(), inputs, value.to_token_stream()),
                Some(ProvideScope {
                    root_path,
                    provider_type,
                }) => {
                    // Mixed site: a factory input of the same name doesn't shadow it.
                    let provider = Ident::new(SCOPE_PROVIDER, Span::mixed_site());
                    let replace_self_type = |tokens| replace_self(tokens, provider_type, None);
                    let value =
                        replace_self(value.to_token_stream(), provider_type, Some(&provider));
                    (
                        replace_self_type(ty.to_token_stream()),
                        inputs
                            .iter()
                            .map(|i| map_input(i, replace_self_type))
                            .collect(),
                        quote! {
                            let #provider: &'prov #provider_type = self.#root_path;
                            #value
                        },
                    )
                }
            };
            // The inputs are resolved with the provider or the scope (`Self`, named: in a scope,
            // `Self` in the inputs was replaced by the provider).
            let bindings = inputs.iter().map(|input| {
                input_binding(input, &quote! { self }, &provider_type, &quote! { 'prov })
            });
            let input_bounds = dedup_bounds(
                inputs
                    .iter()
                    .map(|input| input_bound(input, &quote! { 'prov })),
            );
            let body = quote! {
                #(#bindings)*
                #value
            };
            let bounds = quote! {
                #(Self: #input_bounds,)*
                #where_predicates
            };
            gen_provide_at(
                sources,
                &provider_type,
                generic_params,
                bounds,
                ty,
                body,
                short,
            )
        })
        // In order: the indices follow the order of the attributes.
        .collect()
}

/// Checks that a provider without scopes gives the factory inputs of its struct-level
/// `#[provide]`s: a missing input (or a factory requiring its own output) is then reported at the
/// `#[provide]`, rather than where its value is requested. With scopes, an input can be given by
/// the scopes only.
fn gen_factory_input_checks(
    ident: &Ident,
    generic_params: &[&GenericParam],
    generic_keys: &[proc_macro2::TokenStream],
    where_predicates: &proc_macro2::TokenStream,
    provide_input_attr: &[&syn::Attribute],
) -> proc_macro2::TokenStream {
    let provider_type = quote! { #ident<#(#generic_keys),*> };
    let checks = provide_input_attr
        .iter()
        // Validated in `handle_provider`.
        .map(|a| a.parse_args::<ProvideStructInput>().unwrap())
        .flat_map(|t| match t {
            ProvideStructInput::TypeExprFact(_, inputs, _) => inputs,
            ProvideStructInput::TypeExpr(_, _) => Vec::new(),
        })
        .map(|input| {
            // `Self` is the provider, which this function names: it isn't in an `impl`.
            let input = map_input(&input, |tokens| replace_self(tokens, &provider_type, None));
            if let Some(check) = all_check(&input, &provider_type, &quote! { 'prov }) {
                return check;
            }
            let ty = at_borrow(borrow_fn(input.ty.to_token_stream()));
            // Errors point at the input type, the turbofish argument.
            quote_spanned! {input.ty.span()=>
                let _ = provider.provide::<#ty>();
            }
        })
        .collect::<Vec<_>>();
    if checks.is_empty() {
        return quote! {};
    }
    quote! {
        const _: () = {
            #[allow(dead_code)]
            fn check_factory_inputs<'prov, #(#generic_params),*>(provider: &'prov #provider_type)
                where #where_predicates
            {
                #(#checks)*
            }
        };
    }
}

/// The variable holding the provider in its scopes' struct-level `#[provide]`s, for their field
/// accesses. Prefixed with `_`: unused when the expression doesn't access a field. Declared with a
/// mixed site span: user code can't name it (ex: a factory input of the same name).
const SCOPE_PROVIDER: &str = "__nject_provider";

/// Applies a provider's struct-level `#[provide]` tokens to one of its scopes, where `self` is the
/// scope: `Self` becomes `provider_type` and, with `provider`, `self` in field accesses
/// (`self.field`, `self.0`) becomes that variable holding the provider. A scope's own fields
/// would otherwise shadow the provider's (ex: `self.0`).
///
/// Any other `self` is kept (ex: `self.method()`, `generic(self)`, `self::item`): the scope derefs
/// to the provider. Groups are included (ex: `format!("{}", self.value)`), but not nested `impl`,
/// `trait`, `struct`, `enum`, `union` and `mod` items, which have their own `self` and `Self`.
fn replace_self(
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
                    // Errors point at `self`, keeping the provider's mixed site hygiene.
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

/// A factory input with `f` applied to its pattern and its type (ex: `replace_self`). Each is kept
/// as written if the result doesn't parse.
fn map_input(
    input: &PatType,
    f: impl Fn(proc_macro2::TokenStream) -> proc_macro2::TokenStream,
) -> PatType {
    let mut input = input.clone();
    let pat = syn::parse::Parser::parse2(syn::Pat::parse_single, f(input.pat.to_token_stream()));
    if let Ok(pat) = pat {
        *input.pat = pat;
    }
    if let Ok(ty) = syn::parse2::<Type>(f(input.ty.to_token_stream())) {
        *input.ty = ty;
    }
    input
}

/// Whether the identifier at `index` starts a nested item. `union` is only a keyword before the
/// declaration of a union (`union Name {`, `union Name<` or `union Name where`): it is also a
/// method (ex: `a.union(&self.0)` on sets) or a variable name.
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
/// (ex: `impl Trait for Type { .. }`), or its `;` (ex: `struct Wrapper(Box<Self>);`). Braces
/// between angle brackets don't end it (ex: a const generic default `<const N: usize = { 1 }>`).
fn nested_item_end(tokens: &[TokenTree], start: usize) -> usize {
    let mut angle_depth: usize = 0;
    // Whether the previous token starts `->` or `=>`, whose `>` doesn't close an angle bracket.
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
            _ => prev_arrow_lead = false,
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
    provide_attr_indexes: &'a [(usize, Vec<&'a syn::Attribute>)],
    provide_input_attr: &'a [&'a syn::Attribute],
    scope_input_attr: &'a [&'a syn::Attribute],
    /// The provider's `#[lazy]` fields, by field index.
    lazies: &'a [Option<LazyField>],
    short: &'a Lifetime,
    lint_attrs: &'a proc_macro2::TokenStream,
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
        provide_attr_indexes,
        provide_input_attr,
        scope_input_attr,
        lazies,
        short,
        lint_attrs,
    }: GenScopeOuptutInput<'_>,
) -> syn::Result<proc_macro2::TokenStream> {
    if scope_input_attr.is_empty() {
        return Ok(proc_macro2::TokenStream::new());
    }
    for param in generic_params {
        if let GenericParam::Lifetime(l) = param
            && l.lifetime.ident == "scope"
        {
            return Err(syn::Error::new(
                l.lifetime.span(),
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

    let mut scope_fields = scope_input_attr
        .iter()
        .map(|a| {
            a.parse_args_with(parse_scope_field).map_err(|e| {
                error::combine(
                    syn::Error::new_spanned(a, "Unable to parse scope field."),
                    e,
                )
            })
        })
        .collect::<syn::Result<Vec<_>>>()?;
    // An `#[import]` or `#[arg]` with args is reported, and taken without them: the scope is still
    // generated, as for an invalid `#[provide]` (see `provide_errors`).
    let mut attr_errors = Vec::new();
    for attr in scope_fields.iter_mut().flat_map(|f| &mut f.attrs) {
        for name in ["import", "arg"] {
            if !attr.path().is_ident(name) {
                continue;
            }
            if let Err(e) = ensure_path_only_attr(attr, name) {
                attr_errors.push(e.to_compile_error());
                attr.meta = syn::Meta::Path(attr.path().clone());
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
        .filter_map(|a| crate::core::validate_attrs::<ProvideFieldInput>([a], "provide").err())
        .map(|e| e.to_compile_error())
        .collect::<Vec<_>>();
    let is_valid_provide = |a: &syn::Attribute| {
        a.path().is_ident("provide")
            && (matches!(a.meta, syn::Meta::Path(_)) || a.parse_args::<ProvideFieldInput>().is_ok())
    };
    // A raw identifier (`r#type`) names the scope `type`.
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
        // A field's factory (`#[inject(...)]`), as on the fields of an injectable: the last one.
        // An arg is given to the scope method.
        let factories = scope_fields.iter().zip(&arg_scope_fields)
            .map(|(f, arg)| {
                let mut last = None;
                for attr in f.attrs.iter().filter(|a| a.path().is_ident("inject")) {
                    if *arg {
                        return Err(syn::Error::new_spanned(
                            attr,
                            "an `#[arg]` scope field is given to the scope method: it can't have `#[inject]`",
                        ));
                    }
                    last = Some(attr.parse_args::<InjectExpr>().map_err(|e| {
                        error::combine(syn::Error::new_spanned(attr, "Unable to parse inject attribute"), e)
                    })?);
                }
                Ok(last)
            })
            .collect::<syn::Result<Vec<_>>>()?;
        // The scope's own `#[lazy]` fields: each scope creates its values, from what it gives. An
        // arg is created by the caller.
        let scope_lazies = LazyField::all(scope_fields.iter().copied())?;
        for (field, arg) in scope_fields.iter().zip(&arg_scope_fields) {
            if let (true, Some(attr)) = (*arg, field.attrs.iter().find(|a| a.path().is_ident("lazy"))) {
                return Err(syn::Error::new_spanned(
                    attr,
                    "an `#[arg]` scope field is given to the scope method: it can't be `#[lazy]`",
                ));
            }
        }
        // Strip #[import], #[provide] and #[lazy] from scope field outputs so #[provider] on the
        // scope struct doesn't process them independently: the scope's imports, provides and lazy
        // values are generated below, with its provider's, so that its sources are merged. A scope
        // is also `#[injectable]`: injected, a lazy field is created empty, as by the scope method,
        // unless it has a factory.
        let scope_field_outputs = scope_fields.iter().zip(&scope_lazies).map(|(f, lazy)| {
            let mut f = f.to_owned().to_owned();
            f.ident = None;
            f.attrs.retain(|a| !["import", "provide", "lazy"].iter().any(|name| a.path().is_ident(name)));
            if lazy.is_some() && !f.attrs.iter().any(|a| a.path().is_ident("inject")) {
                let empty = uninit(&f.ty);
                f.attrs.push(syn::parse_quote!(#[inject(#empty)]));
            }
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
        // The provider's `#[provide]`s in the order they are written, as in the provider.
        let mut provides = ProvideSources::default();
        let provide_scope = ProvideScope {
            root_path: &root_path,
            provider_type: match generic_keys {
                [] => quote! { #ident },
                keys => quote! { #ident::<#(#keys),*> },
            },
        };
        let input_provide_outputs = gen_providers_for_provide_attr_on_struct(&mut provides, &scope_ident, &scope_generic_params, &scope_generic_keys, where_predicates, provide_input_attr, Some(&provide_scope), short);
        let provider_lazies = LazySources::Provider { lazies, root_path: &root_path, provider_type: &provide_scope.provider_type };
        let provide_outputs = gen_providers_for_provide_attr_on_fields(&mut provides, &scope_ident, &scope_generic_params, &scope_generic_keys, where_predicates, &fields_path_prefix, fields, provide_attr_indexes, provider_lazies, short);
        // The scope's own fields, after its provider's `#[provide]`s: they win. Imported modules
        // are not implicitly provided, matching root providers (and avoiding conflicts with
        // `#[export(&'prov Self, ...)]`). Other fields give their reference, and what their own
        // `#[provide]`s give. A bare `#[provide]` gives the reference, rather than giving it
        // twice.
        let scope_fields_without_names = scope_fields.iter().map(|f| Field { ident: None, ..(*f).clone() }).collect::<Vec<_>>();
        let scope_fields_without_names = scope_fields_without_names.iter().collect::<Vec<_>>();
        let provide_attr: syn::Attribute = syn::parse_quote! { #[provide] };
        let scope_provide_indexes = scope_fields_without_names.iter().enumerate()
            .map(|(i, f)| {
                let provides = f.attrs.iter().filter(|a| is_valid_provide(a)).collect::<Vec<_>>();
                let is_import = f.attrs.iter().any(|a| a.path().is_ident("import") || a.path().is_ident("lazy"));
                let has_bare_provide = provides.iter().any(|a| matches!(a.meta, syn::Meta::Path(_)));
                let implicit = (!is_import && !has_bare_provide).then_some(&provide_attr);
                (i, implicit.into_iter().chain(provides).collect::<Vec<_>>())
            })
            .collect::<Vec<_>>();
        let scope_provide_outputs = gen_providers_for_provide_attr_on_fields(&mut provides, &scope_ident, &scope_generic_params, &scope_generic_keys, where_predicates, &quote! {}, &scope_fields_without_names, &scope_provide_indexes, LazySources::Owner(&scope_lazies), short);
        // Generate unified imports: combines root's imports + scope's own imports
        // into a single chain so Provider<T> and Iterable<T> impls are merged.
        let import_outputs = gen_unified_scope_imports(GenUnifiedScopeImportsInput {
            lint_attrs,
            scope_ident: &scope_ident,
            scope_generic_params: &scope_generic_params,
            scope_generic_keys: &scope_generic_keys,
            where_predicates,
            root_path: &root_path,
            root_fields: fields,
            root_import_attr_indexes: import_attr_indexes,
            scope_fields,
            scope_import_field_indexes: &scope_import_field_indexes,
            provides: &provides,
            root_type: &quote! { #ident<#(#generic_keys),*> },
        })?;
        // The fields are created in order, each in a local: a factory gets the fields before it
        // that are shared references of the same written type, its elided lifetimes being the
        // scope's (ex: `|work: &Work|` gets the arg `&'scope Work`), and what the provider gives
        // for its other inputs. Mixed site: the factories can't name the locals.
        let field_vars = (0..scope_fields.len())
            .map(|i| Ident::new(&format!("__nject_field{i}"), Span::mixed_site()))
            .collect::<Vec<_>>();
        let scope_field_provides = scope_fields.iter()
            .enumerate()
            .map(|(i, _)| match (arg_scope_fields[i], &factories[i]) {
                (true, _) => {
                    let ident = format_ident!("v{i}");
                    quote!{#ident}
                },
                (false, Some(factory)) => {
                    let inputs = factory.inputs.iter().map(|input| {
                        let key = written_key(&elide_to(&input.ty, "'scope"));
                        let earlier = (0..i).rev().find(|&j| {
                            matches!(&scope_fields[j].ty, Type::Reference(r) if r.mutability.is_none())
                                && written_key(&scope_fields[j].ty) == key
                        });
                        let value = match earlier {
                            Some(j) => field_vars[j].to_token_stream(),
                            None => return input_binding(input, &quote! { self }, &quote! { Self }, &quote! { 'scope }),
                        };
                        quote! { let #input = #value; }
                    });
                    let body = &factory.body;
                    quote! { { #(#inputs)* #body } }
                },
                (false, None) if scope_lazies[i].is_some() => uninit(&scope_fields[i].ty),
                (false, None) => quote!{self.provide()},
            })
            .collect::<Vec<_>>();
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
                pub fn #scope_fn_ident<'scope>(&'scope self, #(#scope_args),*) -> #scope_ident<#(#scope_generic_keys),*>
                {
                    #(let #field_vars = #scope_field_provides;)*
                    #scope_ident(#(#field_vars,)* self)
                }
            }

            #[doc = #scope_struct_doc]
            #[::nject::provider]
            #[::nject::injectable]
            #[derive(::nject::ScopeHelperAttr)]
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

            // Its dependencies can use the scope (ex: to resolve values later). A provider's
            // `#[provide(&'prov Self, self)]` gives the provider's reference instead, in the scope too.
            impl<'prov, #(#scope_generic_params),*> ::nject::Provider<'prov, &'prov #scope_ident<#(#scope_generic_keys),*>> for #scope_ident<#(#scope_generic_keys),*>
                where #where_predicates
            {
                #[inline]
                fn provide(&'prov self) -> &'prov #scope_ident<#(#scope_generic_keys),*> {
                    self
                }
            }

            #(#import_outputs)*
            #(#input_provide_outputs)*
            #(#provide_outputs)*
            #(#scope_provide_outputs)*
        })
    }).collect::<syn::Result<Vec<_>>>()?;
    Ok(quote! {#(#scope_outputs)* #(#provide_errors)* #(#attr_errors)*})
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
            fn arrow() -> Option<u8> { None }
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
