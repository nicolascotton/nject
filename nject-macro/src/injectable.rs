use crate::core::{
    DeriveInput, Factory, error, fresh_ident, input_param_bounds, provided_type, with_lint_attrs,
};
use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use syn::spanned::Spanned;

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
                Some(attr) => {
                    let inputs = attr
                        .inputs
                        .iter()
                        .map(|x| quote! { let #x = provider.provide(); })
                        .collect::<Vec<_>>();
                    let output = &attr.body;
                    if inputs.is_empty() {
                        quote! { #output }
                    } else {
                        quote! {
                            {
                                #(#inputs)*
                                #output
                            }
                        }
                    }
                }
                None => quote! { provider.provide() },
            });
            quote! { #ident(#(#items),*) }
        }
        false => {
            let items = keys.iter().zip(&attributes).map(|(k, a)| match a {
                Some(attr) => {
                    let inputs = attr
                        .inputs
                        .iter()
                        .map(|x| quote! { let #x = provider.provide(); })
                        .collect::<Vec<_>>();
                    let output = &attr.body;
                    quote! {
                        #k: {
                            #(#inputs)*
                            #output
                        }
                    }
                }
                None => quote! { #k: provider.provide() },
            });
            quote! { #ident { #(#items),* } }
        }
    };
    let mut prov_types = Vec::<_>::with_capacity(types.len());
    for (t, a) in types.iter().zip(&attributes) {
        if let Some(attr) = a {
            for attr_type in attr.inputs.iter().map(|x| provided_type(&x.ty)) {
                prov_types.push(quote! {#attr_type});
            }
        } else {
            prov_types.push(quote! {#t});
        }
    }
    prov_types.dedup_by(|a, b| a.to_string() == b.to_string());
    let input_bounds = input_param_bounds(
        &generic_params,
        attributes
            .iter()
            .flatten()
            .flat_map(|a| a.inputs.iter().map(|i| &*i.ty)),
    );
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
    Ok(with_lint_attrs(input, impl_output))
}
