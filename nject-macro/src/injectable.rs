use crate::core::{
    DeriveInput, Factory, borrow_fn, error, fresh_ident, rename_lifetime, uses_params,
    with_lint_attrs,
};
use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use syn::spanned::Spanned;
use syn::{GenericParam, PatType};

pub(crate) fn handle_injectable(input: &DeriveInput) -> syn::Result<TokenStream> {
    input.ensure_struct(
        "injectable",
        Some("to inject an enum, use `#[inject(...)]` with the value to inject"),
    )?;
    let ident = &input.ident;
    let provider_param = fresh_ident(format_ident!("NjectProvider"), &input.to_token_stream());
    let fields = input.fields();
    let types = input.field_types();
    let keys = input.field_idents();
    let attributes = fields
        .iter()
        .map(|f| {
            let mut last = None;
            for attr in f.attrs.iter().filter(|a| a.path().is_ident("inject")) {
                let parsed = attr.parse_args::<Factory>().map_err(|e| {
                    error::combine(
                        syn::Error::new(attr.span(), "Unable to parse inject attribute"),
                        e,
                    )
                })?;
                last = Some(parsed);
            }
            Ok(last)
        })
        .collect::<syn::Result<Vec<_>>>()?;
    let generic_params = input.generic_params();
    let generic_keys = input.generic_keys();
    let lifetime_keys = input.lifetime_keys();
    let prov_lifetimes = match lifetime_keys.is_empty() {
        false => quote! { 'prov: #(#lifetime_keys)+*, },
        true => quote! {},
    };
    let where_predicates = input.where_predicates();
    let creation_output = match keys.is_empty() && !types.is_empty() {
        true => {
            let items = types.iter().zip(&attributes).map(|(_, a)| match a {
                Some(attr) => factory_body(&generic_params, attr),
                None => quote! { provider.provide() },
            });
            quote! { #ident(#(#items),*) }
        }
        false => {
            let items = keys.iter().zip(&attributes).map(|(k, a)| match a {
                Some(attr) => {
                    let body = factory_body(&generic_params, attr);
                    quote! { #k: #body }
                }
                None => quote! { #k: provider.provide() },
            });
            quote! { #ident { #(#items),* } }
        }
    };
    // The fields are provided as is, the factory inputs through `ProvideInput` (see `borrow_fn`).
    let mut bounds = Vec::<_>::with_capacity(types.len());
    for (t, a) in types.iter().zip(&attributes) {
        if let Some(attr) = a {
            for input in &attr.inputs {
                let input = borrow_fn(input.ty.to_token_stream());
                bounds.push(quote! { ::nject::__private::ProvideInput<'prov, #input> });
            }
        } else {
            bounds.push(quote! { ::nject::Provider<'prov, #t> });
        }
    }
    bounds.dedup_by(|a, b| a.to_string() == b.to_string());
    let impl_output = quote! {
        impl<'prov, #(#generic_params,)*#provider_param> ::nject::Injectable<'prov, #provider_param> for #ident<#(#generic_keys),*>
            where
                #prov_lifetimes
                #provider_param: #(#bounds)+*, #where_predicates
        {
            #[inline]
            fn inject(provider: &'prov #provider_param) -> #ident<#(#generic_keys),*> {
                #creation_output
            }
        }
    };
    Ok(with_lint_attrs(input, impl_output))
}

/// The value of an injectable's factory (`provider` is the provider): its inputs, in order, then its
/// body. An input using the generic params of the injectable is passed to a closure higher-ranked
/// over the provider borrow (see `nject::__private::with_input`): bound in the body, its type would
/// need them to outlive `'prov`. So its value can't outlive the factory, unless its type names a
/// lifetime of the injectable rather than the borrow (ex: `&'a Wrapper<T>`, not `&Wrapper<T>`).
pub(crate) fn factory_body(params: &[&GenericParam], factory: &Factory) -> TokenStream {
    let body = &factory.body;
    factory
        .inputs
        .iter()
        .rev()
        .fold(quote! { #body }, |rest, input| {
            let input_fn = borrow_fn(input.ty.to_token_stream());
            if uses_params(params, &input.ty) {
                let PatType { attrs, pat, ty, .. } = input;
                let ty = rename_lifetime(ty.to_token_stream(), "prov", "_");
                quote! {
                    ::nject::__private::with_input::<_, #input_fn, _>(provider, |#(#attrs)* #pat: #ty| { #rest })
                }
            } else {
                quote! {
                    {
                        let #input = ::nject::__private::ProvideInput::<'prov, #input_fn>::provide_input(provider);
                        #rest
                    }
                }
            }
        })
}
