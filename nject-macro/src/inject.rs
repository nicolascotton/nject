use crate::core::{
    DeriveInput, FactoryExpr, borrow_fn, ensure_unreserved_lifetimes, error, fresh_ident,
    with_lint_attrs,
};
use crate::injectable::factory_body;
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
    let input_fns = attributes
        .1
        .iter()
        .map(|x| borrow_fn(quote::ToTokens::to_token_stream(&*x.ty)))
        .collect::<Vec<_>>();
    let where_predicates = match &input.generics.where_clause {
        Some(w) => {
            let predicates = &w.predicates;
            quote! { #predicates }
        }
        None => quote! {},
    };
    let creation_output = factory_body(&generic_params, &attributes.1, &attributes.0);
    let impl_output = quote! {
        impl<'prov, #(#generic_params,)*#provider_param> ::nject::Injectable<'prov, #provider_param> for #ident<#(#generic_keys),*>
            where
                #prov_lifetimes
                #provider_param: #(::nject::ProvideInput<'prov, #input_fns>)+*, #where_predicates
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
