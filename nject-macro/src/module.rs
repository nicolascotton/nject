use crate::core::{
    DeriveInput, FieldFactoryExpr, RequestBounds, TypedFactory, borrow_fn, elide_to_prov,
    fresh_ident, is_long_ref, member, request_value, shorten_shared_ref,
    shorten_shared_ref_to_borrow, with_lint_attrs,
};
use crate::factory::{self, Kind};
use crate::lazy::LazyField;
use crate::source::{self, Source};
use proc_macro2::TokenStream as TokenStream2;
use quote::{ToTokens, format_ident, quote};
use syn::Type;

pub(crate) fn handle_module(input: &DeriveInput) -> syn::Result<TokenStream2> {
    input.ensure_struct("module", None)?;
    let ident = &input.ident;
    let tokens = input.to_token_stream();
    let provider_param = fresh_ident(format_ident!("NjectProvider"), &tokens);
    let requested = fresh_ident(format_ident!("Njecty"), &tokens);
    let out = fresh_ident(format_ident!("nject_out"), &tokens);
    let short = syn::Lifetime::new(&format!("'{out}"), out.span());
    let fields = input.fields().iter().collect::<Vec<_>>();
    let struct_exports = input
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("export"))
        .map(|a| crate::core::parse_attr::<TypedFactory>(a, "struct export"))
        .collect::<syn::Result<Vec<_>>>()?;
    crate::core::validate_attrs::<FieldFactoryExpr>(
        fields
            .iter()
            .flat_map(|f| &f.attrs)
            .filter(|a| a.path().is_ident("export") && !matches!(a.meta, syn::Meta::Path(_))),
        "export",
    )?;
    crate::lazy::ensure_on_fields(&input.attrs)?;
    let lazy_fields = crate::lazy::lazy_fields(&fields, &input.attrs)?;
    let has_lazy = lazy_fields.iter().any(Option::is_some);
    let generic_params = input.generic_params();
    let generic_keys = input.generic_keys();
    let where_predicates = input.where_predicates();

    // Local exports follow the forwarded children: first the struct, then the fields.
    // `Self` in their types is the module: they are only used in impls on the module. The
    // impls are keyed by the export index `At<N>`: their types alone could overlap for some
    // generic args (ex: `T` and `u8` exported by a `Module<T>`).
    let slot = fresh_ident(format_ident!("NjectSlot"), &tokens);
    let children = crate::nested::children(input, &provider_param, &slot, &requested)?;
    // Each nested module has a normal and an eager forwarding key.
    let first = 2 * children.count + 1;
    let provider_ty = quote! { #provider_param };
    // A field's `#[export]`s, or its `#[lazy]`, which exports `&T` (see `crate::lazy`).
    let mut field_exports = Vec::new();
    for (i, field) in fields.iter().enumerate() {
        for attr in field.attrs.iter().filter(|a| a.path().is_ident("export")) {
            if crate::nested::is_import(field) && matches!(attr.meta, syn::Meta::Path(_)) {
                continue;
            }
            let member = member(field, i);
            let (ty, body) = FieldFactoryExpr::of(attr).field_value(field, quote! { self.#member });
            field_exports.push((syn::parse2::<Type>(ty)?, FieldExport::Value(body)));
        }
        if let Some(lazy) = &lazy_fields[i] {
            field_exports.push((lazy.ty.clone(), FieldExport::Lazy(lazy)));
        }
    }
    let types = struct_exports
        .iter()
        .map(|export| elide_to_prov(&export.ty))
        .chain(field_exports.iter().map(|(ty, _)| ty.clone()))
        .collect::<Vec<_>>();
    let lazy = std::iter::repeat_n(false, struct_exports.len())
        .chain(
            field_exports
                .iter()
                .map(|(_, e)| matches!(e, FieldExport::Lazy(_))),
        )
        .collect::<Vec<_>>();
    // Long references (see `nject::__private::LongLeaf`) are given to the temporary providers
    // creating the fields of a struct for their borrow: selected in a `LongLeaf`. They don't get
    // the `#[lazy]` exports (see `nject::__private::LazyLeaf`).
    let sources = types
        .iter()
        .zip(lazy)
        .enumerate()
        .map(|(i, (ty, lazy))| Source::new(ty.to_token_stream(), i + first, lazy))
        .collect::<Vec<_>>();
    let tree = export_tree(&sources.iter().map(Source::leaf).collect::<Vec<_>>());
    let table = if types.len() <= 1 {
        tree.clone()
    } else {
        quote!(::nject::__private::Table<Self>)
    };
    let local = &children.local;
    let input_sources = quote!(::nject::__private::Local<#table, #local>);
    let module_ty = quote! { #ident<#(#generic_keys),*> };
    let provider = syn::Ident::new("__nject_provider", proc_macro2::Span::mixed_site());
    let inputs = ExportInputs {
        tokens: &tokens,
        slot: &slot,
        first,
        sources: &input_sources,
        provider: &provider,
    };
    let mut exports = struct_exports
        .iter()
        .zip(&types)
        .enumerate()
        .map(|(i, (export, ty))| {
            let value = &export.factory.body;
            let bindings = export.factory.inputs.iter().map(factory::binding);
            let (values, keys, bounds) = inputs.values(&export.factory.inputs, i, ty, &provider_ty);
            Export {
                ty: ty.clone(),
                body: quote! {
                    #(let #bindings = #values;)*
                    #value
                },
                keys,
                inputs: bounds,
            }
        })
        .collect::<Vec<_>>();
    // The owner as a projection, rather than a param bound to it: rustc then knows it outlives the
    // borrow, as its components do.
    let owner_of = quote! { ::nject::__private::OwnerOf<'prov, #slot> };
    let owner_ty = quote! { <#provider_param as #owner_of>::Owner };
    exports.extend(
        field_exports
            .into_iter()
            .enumerate()
            .map(|(n, (ty, export))| {
                match export {
                    FieldExport::Value(body) => Export {
                        ty,
                        keys: TokenStream2::new(),
                        inputs: TokenStream2::new(),
                        body,
                    },
                    // Its value is shared by the providers giving it: its inputs are resolved with
                    // the provider owning the module (see `nject::__private::OwnerOf`), on the
                    // first request.
                    FieldExport::Lazy(lazy) => {
                        let i = struct_exports.len() + n;
                        let (values, keys, bounds) =
                            inputs.values(&lazy.factory.inputs, i, &ty, &owner_ty);
                        let member = member(fields[lazy.index], lazy.index);
                        let bindings = lazy.factory.inputs.iter().map(factory::binding);
                        let body = &lazy.factory.body;
                        let value = crate::lazy::value(
                            &quote! { self.#member },
                            quote! {
                                let #provider = <#provider_param as #owner_of>::owner(#provider);
                                #(let #bindings = #values;)*
                                #body
                            },
                        );
                        Export {
                            ty,
                            keys,
                            inputs: quote! { #slot: 'prov, #provider_param: #owner_of, #bounds },
                            body: value,
                        }
                    }
                }
            }),
    );

    let export_outputs = exports.iter().enumerate().map(|(i, export)| {
        let Export {
            ty,
            keys,
            inputs,
            body,
        } = export;
        let index = proc_macro2::Literal::usize_unsuffixed(i + first);
        // A shared reference may be shortened to the caller's lifetime. Keep the written
        // type on the value: in particular an export declared `'static` must really be static.
        let (output_param, outlives, output_ty, result) =
            shorten_shared_ref(ty, body.clone(), &short);
        // A long reference, for the temporary providers: for the borrow.
        let borrow_impl = is_long_ref(ty).then(|| {
            let (output_param, outlives, output_ty, result) =
                shorten_shared_ref_to_borrow(ty, body.clone(), &short);
            quote! {
                impl<'prov, #output_param #(#generic_params,)* #keys #provider_param, #slot> ::nject::__private::RefInjectableBorrow<'prov, ::nject::__private::At<#index>, #output_ty, #provider_param, #slot> for #ident<#(#generic_keys),*>
                    where
                        #outlives #inputs #where_predicates
                {
                    #[inline]
                    fn inject_borrow(&'prov self, #provider: &'prov #provider_param) -> #output_ty {
                        #result
                    }
                }
            }
        });
        quote! {
            impl<'prov, #output_param #(#generic_params,)* #keys #provider_param, #slot> ::nject::__private::RefInjectable<'prov, ::nject::__private::At<#index>, #output_ty, #provider_param, #slot> for #ident<#(#generic_keys),*>
                where
                    #outlives #inputs #where_predicates
            {
                #[inline]
                fn inject(&'prov self, #provider: &'prov #provider_param) -> #output_ty {
                    #result
                }
            }

            #borrow_impl
        }
    });

    // Iteration needs every typed leaf. Single-value selection only needs the local table.
    let iterate = quote! { ::nject::__private::IterateExports<'prov, #requested, Self, #provider_param, #slot> };
    // Forward public children in both representations, before the module's own exports.
    let with_forwarded = |local: TokenStream2| match &children.public {
        Some(public) => quote!(::nject::__private::Node<#public, #local>),
        None => local,
    };
    let (tree, table) = (with_forwarded(tree), with_forwarded(table));
    let nested = children.output;
    let export_bounds = children
        .public
        .as_ref()
        .map(|public| quote!(#public: ::nject::__private::ExportTree<#requested, &'prov ()>,));
    let eager = (has_lazy || children.public.is_some()).then(|| {
        let tree = quote! { <#table as ::nject::__private::ExportTree<#requested, &'prov ()>> };
        quote! {
            const EAGER_LAST: usize = #tree::EAGER_LAST;
            const EAGER_BORROW: bool = #tree::EAGER_BORROW;
            const EAGER_FIXED_LAST: usize = #tree::EAGER_FIXED_LAST;
        }
    });
    let records_impl = source::records(
        &sources,
        &module_ty,
        &generic_params,
        &where_predicates,
        None,
    );
    let acc = fresh_ident(format_ident!("NjectAcc"), &tokens);
    let rev = fresh_ident(format_ident!("NJECT_REVERSE"), &tokens);
    let exports_tree_output = quote! {
        #nested
        #records_impl
        impl<'prov, #(#generic_params,)* #requested> ::nject::__private::ModuleExports<#requested, &'prov ()> for #ident<#(#generic_keys),*>
            where #export_bounds #where_predicates
        {
            const LAST: usize = <#table as ::nject::__private::ExportTree<#requested, &'prov ()>>::LAST;
            const BORROW: bool = <#table as ::nject::__private::ExportTree<#requested, &'prov ()>>::BORROW;
            const FIXED_LAST: usize = <#table as ::nject::__private::ExportTree<#requested, &'prov ()>>::FIXED_LAST;
            #eager
        }

        impl<'prov, #(#generic_params,)* #provider_param, #requested, #slot> ::nject::__private::IterateModule<'prov, #requested, #provider_param, #slot> for #ident<#(#generic_keys),*>
            where #tree: #iterate, #where_predicates
        {
            const COUNT: usize = <#tree as #iterate>::COUNT;

            #[inline]
            fn nth(&'prov self, provider: &'prov #provider_param, index: usize) -> ::core::option::Option<#requested> {
                <#tree as #iterate>::nth(self, provider, index)
            }
            #[inline(always)]
            fn fold<#acc, const #rev: bool>(&'prov self, provider: &'prov #provider_param, range: ::nject::__private::Traversal<#rev>, init: #acc, f: &mut impl ::core::ops::FnMut(#acc, #requested) -> #acc) -> #acc {
                <#tree as #iterate>::fold(self, provider, range, init, f)
            }
        }

    };

    // Only a cache independent of the importing provider can be shared between providers.
    let borrowable = lazy_fields
        .iter()
        .flatten()
        .all(|l| l.factory.inputs.is_empty())
        .then(|| {
            quote! {
                impl<#(#generic_params),*> ::nject::__private::BorrowableModule for #module_ty
                    where #where_predicates {}
            }
        });
    Ok(with_lint_attrs(
        input,
        quote! {
            #(#export_outputs)*
            #exports_tree_output
            #borrowable
            impl<#(#generic_params,)* #provider_param> ::nject::__private::AsModule<#provider_param> for #ident<#(#generic_keys),*>
                where #where_predicates {
                type Module = Self;
                #[inline]
                fn as_module(&self) -> &Self { self }
            }
        },
    ))
}

/// An export of a module's field.
enum FieldExport<'a> {
    /// An `#[export]`: its value.
    Value(TokenStream2),
    /// A `#[lazy]`.
    Lazy(&'a LazyField),
}

/// The factory inputs of a module's exports.
struct ExportInputs<'a> {
    /// The tokens of the module, for fresh names.
    tokens: &'a TokenStream2,
    /// Position of this import in its provider.
    slot: &'a syn::Ident,
    first: usize,
    sources: &'a TokenStream2,
    /// Hygienic binding, never shadowed by the user's input patterns.
    provider: &'a syn::Ident,
}

impl ExportInputs<'_> {
    /// The values of the factory inputs of the export number `i` (from 0) giving `ty`, from
    /// `provider`, of type `provider_ty`: with the params of their keys (see `RequestBounds`), each
    /// followed by a comma, and their bounds.
    ///
    /// An input asking for the type of its export gets the last export of that type written before
    /// it in the module (see `nject::__private::ExportInput`), else the source before the module
    /// (see `nject::__private::Previous`): the provider knows its position. The first export has
    /// no export before it.
    fn values(
        &self,
        arguments: &[syn::PatType],
        i: usize,
        ty: &Type,
        provider_ty: &TokenStream2,
    ) -> (Vec<TokenStream2>, TokenStream2, TokenStream2) {
        let (tokens, slot) = (self.tokens, self.slot);
        let provider = self.provider;
        let own = borrow_fn(ty.to_token_stream());
        let index = proc_macro2::Literal::usize_unsuffixed(i + self.first);
        let sources = self.sources;
        let mut bounds = RequestBounds::new(tokens);
        let (mut export_bounds, mut export_params) = (Vec::new(), Vec::new());
        let values = arguments.iter()
            .map(|arg| {
                let request = match Kind::new(arg) {
                    Kind::One(r) => r,
                    Kind::All(f) => {
                        bounds.iterate(provider_ty, &f, &quote!('prov));
                        return factory::iter(&f, &quote!(#provider), provider_ty);
                    }
                };
                let request = quote! {
                    ::nject::__private::Previous<#request, #own, #slot>
                };
                if i == 0 && self.first == 1 {
                    bounds.add(provider_ty, &request, &quote! { 'prov });
                    return request_value(&request, &quote! { #provider }, provider_ty);
                }
                // The key and the request made to the provider are params bound to their
                // projections, like the keys of requests (see `RequestBounds`).
                let n = export_params.len();
                let key = fresh_ident(format_ident!("NjectExportKey{n}"), tokens);
                let requested = fresh_ident(format_ident!("NjectExportRequest{n}"), tokens);
                export_params.push(quote! { #key, #requested, });
                let input = quote! { ::nject::__private::ExportInput<'prov, Self, #provider_ty, #request, #slot> };
                let requested = requested.to_token_stream();
                bounds.add(provider_ty, &requested, &quote! { 'prov });
                export_bounds.push(quote! {
                    #sources: ::nject::__private::ExportKey<#request, &'prov (), #own, #index, K = #key>,
                    #key: ::nject::__private::ExportInput<'prov, Self, #provider_ty, #request, #slot, Request = #requested>,
                    #requested: ::nject::__private::Request<&'prov ()>,
                });
                let value = request_value(&requested, &quote! { #provider }, provider_ty);
                quote! { <#key as #input>::value(self, #provider, #value) }
            })
            .collect::<Vec<_>>();
        let (keys, predicates) = (bounds.params(), bounds.predicates());
        (
            values,
            quote! { #(#export_params)* #keys },
            quote! { #(#export_bounds)* #predicates },
        )
    }
}

/// An export of a module: its type, the types its factory takes from the provider (as functions of
/// the provider borrow, see `borrow_fn`), and the body creating it (`self` is the module, `provider`
/// the provider).
struct Export {
    ty: Type,
    /// The params of the keys of the factory inputs (see `RequestBounds`), each followed by a
    /// comma.
    keys: TokenStream2,
    /// The bounds requesting the factory inputs.
    inputs: TokenStream2,
    body: TokenStream2,
}

/// Balanced `nject::__private::Node`s of the leaves: the depth of the type comparisons grows with
/// the logarithm of the number of exports.
pub(crate) fn export_tree(leaves: &[TokenStream2]) -> TokenStream2 {
    match leaves {
        [] => quote! { ::nject::__private::Empty },
        [leaf] => leaf.clone(),
        _ => {
            let (left, right) = leaves.split_at(leaves.len() / 2);
            let (left, right) = (export_tree(left), export_tree(right));
            quote! { ::nject::__private::Node<#left, #right> }
        }
    }
}

/// What a module whose attributes are invalid gets: no exports. Without them, the providers
/// importing the module would add misleading errors.
pub(crate) fn gen_fallback_impls(input: &DeriveInput) -> TokenStream2 {
    let ident = &input.ident;
    let tokens = input.to_token_stream();
    let provider_param = fresh_ident(format_ident!("NjectProvider"), &tokens);
    let requested = fresh_ident(format_ident!("Njecty"), &tokens);
    let generic_params = input.generic_params();
    let generic_keys = input.generic_keys();
    let where_predicates = input.where_predicates();
    quote! {
        impl<#(#generic_params),*> ::nject::__private::BorrowableModule for #ident<#(#generic_keys),*>
            where #where_predicates {}

        impl<'prov, #(#generic_params,)* #requested> ::nject::__private::ModuleExports<#requested, &'prov ()> for #ident<#(#generic_keys),*>
            where #where_predicates
        {
            const LAST: usize = 0;
        }

        impl<#(#generic_params,)* #provider_param> ::nject::__private::AsModule<#provider_param> for #ident<#(#generic_keys),*>
            where #where_predicates
        {
            type Module = Self;
            fn as_module(&self) -> &Self { self }
        }
    }
}
