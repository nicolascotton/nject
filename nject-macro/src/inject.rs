use crate::core::{
    DeriveInput, FactoryExpr, ensure_unreserved_lifetimes, error, fresh_ident, input_param_bounds,
    provided_type, with_lint_attrs,
};
use proc_macro::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Error, Expr, PatType, Token,
    parse::{Parse, ParseStream},
};

struct InjectExpr(Box<Expr>, Vec<PatType>);
impl Parse for InjectExpr {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        if input.peek(Token![|]) {
            let expr = FactoryExpr::parse(input)?;
            Ok(InjectExpr(expr.body, expr.inputs))
        } else {
            Ok(InjectExpr(input.parse()?, vec![]))
        }
    }
}

pub(crate) fn handle_inject(item: TokenStream, attr: TokenStream) -> syn::Result<TokenStream> {
    let input = syn::parse::<DeriveInput>(item)?;
    ensure_unreserved_lifetimes(&input.generics)?;
    let attr_tokens = proc_macro2::TokenStream::from(attr.clone());
    let attributes: InjectExpr = syn::parse(attr).map_err(|e| {
        error::combine(Error::new(e.span(), "Unable to parse inject attribute."), e)
    })?;
    let ident = &input.ident;
    let provider_param = fresh_ident(
        format_ident!("NjectProvider"),
        &quote! { #input #attr_tokens },
    );
    let generic_params = input.generic_params();
    let generic_keys = input.generic_keys();
    let lifetime_keys = input.lifetime_keys();
    let prov_lifetimes = match lifetime_keys.is_empty() {
        false => quote! { 'prov: #(#lifetime_keys)+*, },
        true => quote! {},
    };
    let prov_types = attributes
        .1
        .iter()
        .map(|x| provided_type(&x.ty))
        .collect::<Vec<_>>();
    let input_bounds = input_param_bounds(&generic_params, attributes.1.iter().map(|x| &*x.ty));
    let where_predicates = match &input.generics.where_clause {
        Some(w) => {
            let predicates = &w.predicates;
            quote! { #predicates }
        }
        None => quote! {},
    };
    let prov_input = attributes
        .1
        .iter()
        .map(|x| quote! { let #x = provider.provide(); })
        .collect::<Vec<_>>();
    let factory = attributes.0;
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
