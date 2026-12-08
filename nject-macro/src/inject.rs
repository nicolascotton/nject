use crate::core::{
    DeriveInput, Factory, ensure_unreserved_lifetimes, error, fresh_ident, input_request,
    request_bound, with_lint_attrs,
};
use crate::injectable::factory_body;
use proc_macro::TokenStream;
use quote::{format_ident, quote};
use syn::Error;

pub(crate) fn handle_inject(item: TokenStream, attr: TokenStream) -> syn::Result<TokenStream> {
    let input = syn::parse::<DeriveInput>(item)?;
    ensure_unreserved_lifetimes(&input.generics)?;
    let attr_tokens = proc_macro2::TokenStream::from(attr.clone());
    let attributes: Factory = syn::parse(attr).map_err(|e| {
        error::combine(Error::new(e.span(), "Unable to parse inject attribute."), e)
    })?;
    let ident = &input.ident;
    let names = quote! { #input #attr_tokens };
    let provider_param = fresh_ident(format_ident!("NjectProvider"), &names);
    let generic_params = input.generic_params();
    let generic_keys = input.generic_keys();
    let lifetime_keys = input.lifetime_keys();
    let prov_lifetimes = match lifetime_keys.is_empty() {
        false => quote! { 'prov: #(#lifetime_keys)+*, },
        true => quote! {},
    };
    let provider_ty = quote! { #provider_param };
    let input_bounds = attributes
        .inputs
        .iter()
        .map(|x| {
            let request = input_request(quote::ToTokens::to_token_stream(&*x.ty));
            request_bound(&provider_ty, &request, &quote! { 'prov })
        })
        .collect::<Vec<_>>();
    let where_predicates = input.where_predicates();
    let creation_output = factory_body(&generic_params, &attributes, false);
    let impl_output = quote! {
        impl<'prov, #(#generic_params,)*#provider_param> ::nject::Injectable<'prov, #provider_param> for #ident<#(#generic_keys),*>
            where
                #prov_lifetimes
                #(#input_bounds)* #where_predicates
        {
            #[inline]
            fn inject(provider: &'prov #provider_param) -> #ident<#(#generic_keys),*> {
                #creation_output
            }
        }
    };
    let impl_output = with_lint_attrs(&input, impl_output);
    let output = quote! {
        #input

        #impl_output
    };
    Ok(output.into())
}
