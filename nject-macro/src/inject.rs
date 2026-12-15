use crate::core::{
    DeriveInput, Factory, RequestBounds, ensure_unreserved_lifetimes, error, fresh_ident,
    inject_impl, input_request, with_lint_attrs,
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
    attributes.reject_previous()?;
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
    let mut input_bounds = RequestBounds::new(&names);
    for input in &attributes.inputs {
        if let Some(f) = crate::factory::all(input) {
            input_bounds.iterate(&provider_ty, &f, &quote!('prov));
            continue;
        }
        let request = input_request(quote::ToTokens::to_token_stream(&*input.ty));
        input_bounds.add(&provider_ty, &request, &quote! { 'prov });
    }
    let (keys, input_bounds) = (input_bounds.params(), input_bounds.predicates());
    let where_predicates = input.where_predicates();
    let creation_output = factory_body(&generic_params, &attributes, false, &provider_ty);
    let impl_output = inject_impl(
        &names,
        quote! { 'prov, #(#generic_params,)* #keys #provider_param },
        &provider_ty,
        &quote! { #ident<#(#generic_keys),*> },
        quote! { #prov_lifetimes #input_bounds #where_predicates },
        creation_output,
    );
    let standalone = (lifetime_keys.is_empty() && attributes.inputs.is_empty()).then(|| quote! {
        impl<#(#generic_params),*> ::nject::__private::Standalone for #ident<#(#generic_keys),*> where #where_predicates {}
    });
    let impl_output = with_lint_attrs(&input, quote!(#standalone #impl_output));
    let output = quote! {
        #input

        #impl_output
    };
    Ok(output.into())
}
