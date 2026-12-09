use crate::core::{
    DeriveInput, FieldFactoryExpr, RequestBounds, TypedFactory, borrow_fn, elide_to_prov, error,
    fresh_ident, input_request, is_long_ref, member, request_value, shorten_shared_ref,
    shorten_shared_ref_to_borrow, with_lint_attrs,
};
use proc_macro2::TokenStream as TokenStream2;
use quote::{ToTokens, format_ident, quote};
use syn::{Type, spanned::Spanned};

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
        .map(|a| {
            a.parse_args::<TypedFactory>().map_err(|e| {
                error::combine(
                    syn::Error::new(a.span(), "Unable to parse struct export attribute."),
                    e,
                )
            })
        })
        .collect::<syn::Result<Vec<_>>>()?;
    let field_export_attrs = fields
        .iter()
        .enumerate()
        .flat_map(|(i, f)| {
            f.attrs
                .iter()
                .filter(|a| a.path().is_ident("export"))
                .map(move |a| (i, a))
        })
        .collect::<Vec<_>>();
    crate::core::validate_attrs::<FieldFactoryExpr>(
        field_export_attrs
            .iter()
            .map(|(_, a)| *a)
            .filter(|a| !matches!(a.meta, syn::Meta::Path(_))),
        "export",
    )?;
    let generic_params = input.generic_params();
    let generic_keys = input.generic_keys();
    let where_predicates = input.where_predicates();

    // The exports, numbered from 1 in the order they are written: on the struct, then on the
    // fields. `Self` in their types is the module: they are only used in impls on the module. The
    // impls are keyed by the export index `At<N>`: their types alone could overlap for some
    // generic args (ex: `T` and `u8` exported by a `Module<T>`).
    let provider_ty = quote! { #provider_param };
    let field_exports = field_export_attrs
        .iter()
        .map(|(i, attr)| {
            let field = fields[*i];
            let member = member(field, *i);
            let (ty, body) = FieldFactoryExpr::of(attr).field_value(field, quote! { self.#member });
            Ok((syn::parse2::<Type>(ty)?, body))
        })
        .collect::<syn::Result<Vec<_>>>()?;
    let types = struct_exports
        .iter()
        .map(|export| elide_to_prov(&export.ty))
        .chain(field_exports.iter().map(|(ty, _)| ty.clone()))
        .collect::<Vec<_>>();
    // Long references (see `nject::__private::LongLeaf`) are given to the temporary providers
    // creating the fields of a struct for their borrow: selected in a `LongLeaf`.
    let tree = export_tree(
        &types
            .iter()
            .enumerate()
            .map(|(i, ty)| {
                let index = proc_macro2::Literal::usize_unsuffixed(i + EXPORT_INDEX_START);
                let long = is_long_ref(ty);
                let ty = borrow_fn(ty.to_token_stream());
                match long {
                    true => quote! { ::nject::__private::LongLeaf<#ty, #index> },
                    false => quote! { ::nject::__private::Leaf<#ty, #index> },
                }
            })
            .collect::<Vec<_>>(),
    );
    // An input asking for the type of its export gets the last export of that type written before
    // it in the module (see `nject::__private::ExportInput`), else the source before the module
    // (see `nject::__private::Previous`): the provider knows its position. The first export has
    // no export before it.
    let module_ty = quote! { #ident<#(#generic_keys),*> };
    let mut exports = struct_exports
        .iter()
        .zip(&types)
        .enumerate()
        .map(|(i, (export, ty))| {
            let inputs = &export.factory.inputs;
            let value = &export.factory.body;
            let own = borrow_fn(ty.to_token_stream());
            let index = proc_macro2::Literal::usize_unsuffixed(i + EXPORT_INDEX_START);
            let mut bounds = RequestBounds::new(&tokens);
            let (mut export_bounds, mut export_params) = (Vec::new(), Vec::new());
            let values = inputs
                .iter()
                .map(|input| {
                    let request = input_request(input.ty.to_token_stream());
                    let request = quote! {
                        ::nject::__private::Previous<#request, #own, ::nject::__private::InModule<#module_ty>>
                    };
                    if i == 0 {
                        bounds.add(&provider_ty, &request, &quote! { 'prov });
                        return request_value(&request, &quote! { provider }, &provider_ty);
                    }
                    // The key and the request made to the provider are params bound to their
                    // projections, like the keys of requests (see `RequestBounds`).
                    let n = export_params.len();
                    let key = fresh_ident(format_ident!("NjectExportKey{n}"), &tokens);
                    let requested = fresh_ident(format_ident!("NjectExportRequest{n}"), &tokens);
                    export_params.push(quote! { #key, #requested, });
                    let input = quote! { ::nject::__private::ExportInput<'prov, Self, #provider_ty, #request> };
                    let requested = requested.to_token_stream();
                    bounds.add(&provider_ty, &requested, &quote! { 'prov });
                    export_bounds.push(quote! {
                        #tree: ::nject::__private::ExportKey<#request, &'prov (), #own, #index, K = #key>,
                        #key: ::nject::__private::ExportInput<'prov, Self, #provider_ty, #request, Request = #requested>,
                        #requested: ::nject::__private::Request<&'prov ()>,
                    });
                    let value = request_value(&requested, &quote! { provider }, &provider_ty);
                    quote! { <#key as #input>::value(self, provider, #value) }
                })
                .collect::<Vec<_>>();
            let predicates = bounds.predicates();
            Export {
                ty: ty.clone(),
                body: quote! {
                    #(let #inputs = #values;)*
                    #value
                },
                keys: {
                    let keys = bounds.params();
                    quote! { #(#export_params)* #keys }
                },
                inputs: quote! { #(#export_bounds)* #predicates },
            }
        })
        .collect::<Vec<_>>();
    exports.extend(field_exports.into_iter().map(|(ty, body)| Export {
        ty,
        keys: TokenStream2::new(),
        inputs: TokenStream2::new(),
        body,
    }));

    let export_outputs = exports.iter().enumerate().map(|(i, export)| {
        let Export {
            ty,
            keys,
            inputs,
            body,
        } = export;
        let index = proc_macro2::Literal::usize_unsuffixed(i + EXPORT_INDEX_START);
        // A shared reference may be shortened to the caller's lifetime. Keep the written
        // type on the value: in particular an export declared `'static` must really be static.
        let (output_param, outlives, output_ty, result) =
            shorten_shared_ref(ty, body.clone(), &short);
        // A long reference, for the temporary providers: for the borrow.
        let borrow_impl = is_long_ref(ty).then(|| {
            let (output_param, outlives, output_ty, result) =
                shorten_shared_ref_to_borrow(ty, body.clone(), &short);
            quote! {
                impl<'prov, #output_param #(#generic_params,)* #keys #provider_param> ::nject::__private::RefInjectableBorrow<'prov, ::nject::__private::At<#index>, #output_ty, #provider_param> for #ident<#(#generic_keys),*>
                    where
                        #outlives #inputs #where_predicates
                {
                    #[inline]
                    fn inject_borrow(&'prov self, provider: &'prov #provider_param) -> #output_ty {
                        #result
                    }
                }
            }
        });
        quote! {
            impl<'prov, #output_param #(#generic_params,)* #keys #provider_param> ::nject::__private::RefInjectable<'prov, ::nject::__private::At<#index>, #output_ty, #provider_param> for #ident<#(#generic_keys),*>
                where
                    #outlives #inputs #where_predicates
            {
                #[inline]
                fn inject(&'prov self, provider: &'prov #provider_param) -> #output_ty {
                    #result
                }
            }

            #borrow_impl
        }
    });

    // A provider selects the module's last export of a type, and iterates over all of them, through
    // their tree.
    let iterate =
        quote! { ::nject::__private::IterateExports<'prov, #requested, Self, #provider_param> };
    let exports_tree_output = quote! {
        impl<'prov, #(#generic_params,)* #requested> ::nject::__private::ModuleExports<#requested, &'prov ()> for #ident<#(#generic_keys),*>
            where #where_predicates
        {
            const LAST: usize = <#tree as ::nject::__private::ExportTree<#requested, &'prov ()>>::LAST;
            const BORROW: bool = <#tree as ::nject::__private::ExportTree<#requested, &'prov ()>>::BORROW;
            const FIXED_LAST: usize = <#tree as ::nject::__private::ExportTree<#requested, &'prov ()>>::FIXED_LAST;
        }

        impl<'prov, #(#generic_params,)* #provider_param, #requested> ::nject::__private::IterateModule<'prov, #requested, #provider_param> for #ident<#(#generic_keys),*>
            where #tree: #iterate, #where_predicates
        {
            const COUNT: usize = <#tree as #iterate>::COUNT;

            #[inline]
            fn nth(&'prov self, provider: &'prov #provider_param, index: usize) -> ::core::option::Option<#requested> {
                <#tree as #iterate>::nth(self, provider, index)
            }
        }

    };

    Ok(with_lint_attrs(
        input,
        quote! {
            #(#export_outputs)*
            #exports_tree_output
            impl<#(#generic_params,)* #provider_param> ::nject::__private::AsModule<#provider_param> for #ident<#(#generic_keys),*>
                where #where_predicates {
                type Module = Self;
                #[inline]
                fn as_module(&self) -> &Self { self }
            }
        },
    ))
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

/// The index of the first export, in `nject::__private::RefInjectable`: from 1, the number of an
/// `nject::__private::Leaf` of the module's `nject::__private::ModuleExports` tree, where `0` means
/// "no export".
const EXPORT_INDEX_START: usize = 1;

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
