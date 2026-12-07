use crate::core::{
    DeriveInput, FieldFactoryExpr, TypedFactory, elide_to_prov, error, fresh_ident,
    input_param_bounds, member, provided_type, shorten_shared_ref, with_lint_attrs,
};
use proc_macro2::TokenStream as TokenStream2;
use quote::{ToTokens, format_ident, quote};
use syn::{GenericParam, Type, spanned::Spanned};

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
    let lifetime_keys = input.lifetime_keys();
    let where_predicates = input.where_predicates();
    let type_param_idents = generic_params
        .iter()
        .filter_map(|p| match p {
            GenericParam::Type(t) => Some(&t.ident),
            _ => None,
        })
        .collect::<Vec<_>>();

    // The exports, numbered from 1 in the order they are written: on the struct, then on the
    // fields. `Self` in their types is the module: they are only used in impls on the module. The
    // impls are keyed by the export index `At<N>`: their types alone could overlap for some
    // generic args (ex: `T` and `u8` exported by a `Module<T>`).
    let mut exports = struct_exports
        .iter()
        .map(|export| {
            let inputs = &export.factory.inputs;
            let value = &export.factory.body;
            Export {
                ty: elide_to_prov(&export.ty),
                bounds: inputs.iter().map(|i| provided_type(&i.ty)).collect(),
                input_bounds: input_param_bounds(&generic_params, inputs.iter().map(|i| &*i.ty)),
                body: quote! {
                    #(let #inputs = provider.provide();)*
                    #value
                },
            }
        })
        .collect::<Vec<_>>();
    for (i, attr) in &field_export_attrs {
        let field = fields[*i];
        let member = member(field, *i);
        let (ty, body) = FieldFactoryExpr::of(attr).field_value(field, quote! { self.#member });
        exports.push(Export {
            ty: syn::parse2(ty)?,
            bounds: Vec::new(),
            input_bounds: TokenStream2::new(),
            body,
        });
    }
    let tree = export_tree(
        &exports
            .iter()
            .enumerate()
            .map(|(i, export)| {
                let ty = &export.ty;
                let index = proc_macro2::Literal::usize_unsuffixed(i + EXPORT_INDEX_START);
                quote! { ::nject::__private::Leaf<#ty, #index> }
            })
            .collect::<Vec<_>>(),
    );

    let export_outputs = exports.iter().enumerate().map(|(i, export)| {
        let Export {
            ty,
            bounds,
            input_bounds,
            body,
        } = export;
        let index = proc_macro2::Literal::usize_unsuffixed(i + EXPORT_INDEX_START);
        // A shared reference may be shortened to the caller's lifetime. Keep the written
        // type on the value: in particular an export declared `'static` must really be static.
        let (output_param, outlives, output_ty, result) =
            shorten_shared_ref(ty, body.clone(), &short);
        quote! {
            impl<'prov, #output_param #(#generic_params,)*#provider_param> ::nject::__private::RefInjectable<'prov, ::nject::__private::At<#index>, #output_ty, #provider_param> for #ident<#(#generic_keys),*>
                where
                    #outlives #input_bounds #provider_param: #(::nject::Provider<'prov, #bounds>)+*, #where_predicates
            {
                #[inline]
                fn inject(&'prov self, provider: &'prov #provider_param) -> #output_ty {
                    #result
                }
            }
        }
    });

    // A provider selects the module's last export of a type, and iterates over all of them, through
    // their tree.
    let exports_tree_output = quote! {
        impl<'prov, #(#generic_params,)* #requested> ::nject::__private::ModuleExports<#requested, &'prov ()> for #ident<#(#generic_keys),*>
            where
                #(#lifetime_keys: 'prov,)*
                #(#type_param_idents: 'prov,)*
                #where_predicates
        {
            const LAST: usize = <#tree as ::nject::__private::ExportTree<#requested, ()>>::LAST;
        }

        impl<'prov, #(#generic_params,)* #provider_param: 'prov, #requested> ::nject::__private::IterateModule<'prov, #requested, #provider_param> for #ident<#(#generic_keys),*>
            where Self: 'prov, #(#lifetime_keys: 'prov,)* #(#type_param_idents: 'prov,)*
                  #tree: ::nject::__private::IterateTree<#requested, (&'prov Self, &'prov #provider_param)>, #where_predicates
        {
            const COUNT: usize = <#tree as ::nject::__private::IterateTree<#requested, (&'prov Self, &'prov #provider_param)>>::COUNT;

            #[inline]
            fn nth(&'prov self, provider: &'prov #provider_param, index: usize) -> ::core::option::Option<#requested> {
                <#tree as ::nject::__private::IterateTree<#requested, (&'prov Self, &'prov #provider_param)>>::nth((self, provider), index)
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

/// An export of a module: its type, the types its factory takes from the provider, and the body
/// creating it (`self` is the module, `provider` the provider).
struct Export {
    ty: Type,
    bounds: Vec<TokenStream2>,
    /// The bounds making the types in `bounds` valid (see `input_param_bounds`).
    input_bounds: TokenStream2,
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
