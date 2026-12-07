use crate::core::{
    DeriveInput, Factory, ensure_unreserved_lifetimes, error, fresh_ident, input_param_bounds,
    provided_type, with_lint_attrs,
};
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
    let prov_types = attributes
        .inputs
        .iter()
        .map(|x| provided_type(&x.ty))
        .collect::<Vec<_>>();
    let input_bounds =
        input_param_bounds(&generic_params, attributes.inputs.iter().map(|x| &*x.ty));
    let where_predicates = input.where_predicates();
    let prov_input = attributes
        .inputs
        .iter()
        .map(|x| quote! { let #x = provider.provide(); })
        .collect::<Vec<_>>();
    let factory = attributes.body;
    let creation_output = quote! {
       #(#prov_input)*
       #factory
    };
    let impl_output = quote! {
        impl<'prov, #(#generic_params,)*#provider_param> ::nject::Injectable<'prov, #provider_param> for #ident<#(#generic_keys),*>
            where
                #prov_lifetimes
                #input_bounds
                #provider_param: #(::nject::Provider<'prov, #prov_types>)+*, #where_predicates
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
