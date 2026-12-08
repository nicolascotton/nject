use crate::core::{
    DeriveInput, FactoryExpr, borrow_fn, error, fresh_ident, rename_lifetime, uses_params,
};
use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::{
    Expr, GenericParam, Ident, PatType, Token,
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
    // The last `#[inject]` of a field is used, but all of them must be valid.
    let attributes = fields
        .iter()
        .map(|f| {
            let mut last = None;
            for attr in f.attrs.iter().filter(|a| a.path().is_ident("inject")) {
                let parsed = attr.parse_args::<InjectExpr>().map_err(|e| {
                    error::combine(
                        syn::Error::new_spanned(attr, "Unable to parse inject attribute"),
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
    let where_predicates = match &input.generics.where_clause {
        Some(w) => {
            let predicates = &w.predicates;
            quote! { #predicates }
        }
        None => quote! {},
    };
    let creation_output = match keys.is_empty() && !types.is_empty() {
        true => {
            let items = types.iter().zip(&attributes).map(|(_, a)| match a {
                Some(attr) => factory_body(&generic_params, &attr.1, &attr.0),
                None => quote! { provider.provide() },
            });
            quote! { #ident(#(#items),*) }
        }
        false => {
            let items = keys.iter().zip(&attributes).map(|(k, a)| match a {
                Some(attr) => {
                    let body = factory_body(&generic_params, &attr.1, &attr.0);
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
            for input in &attr.1 {
                let input = borrow_fn(input.ty.to_token_stream());
                bounds.push(quote! { ::nject::ProvideInput<'prov, #input> });
            }
        } else {
            bounds.push(quote! { ::nject::Provider<'prov, #t> });
        }
    }
    bounds.dedup_by(|a, b| a.to_string() == b.to_string());
    Ok(quote! {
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
    })
}

/// The value of an injectable's factory (`provider` is the provider): its inputs, in order, then
/// its body. An input using the generic params of the injectable is passed to a closure
/// higher-ranked over the provider borrow (see `nject::with_input`): bound in the body, its type
/// would need them to outlive `'prov`. So its value can't outlive the factory, unless its type
/// names a lifetime of the injectable rather than the borrow (ex: `&'a Wrapper<T>`, not
/// `&Wrapper<T>`).
pub(crate) fn factory_body(
    params: &[&GenericParam],
    inputs: &[PatType],
    body: &Expr,
) -> TokenStream {
    inputs.iter().rev().fold(quote! { #body }, |rest, input| {
        let input_fn = borrow_fn(input.ty.to_token_stream());
        if uses_params(params, &input.ty) {
            let PatType { attrs, pat, ty, .. } = input;
            let ty = rename_lifetime(ty.to_token_stream(), "prov", "_");
            // Declared before the call: without an expected signature, which names the input
            // through a projection, the closure takes its signature from its input's type, whose
            // elided lifetime makes it higher-ranked.
            let factory = Ident::new("__nject_factory", Span::mixed_site());
            quote! {
                {
                    let #factory = |#(#attrs)* #pat: #ty| { #rest };
                    ::nject::with_input::<_, #input_fn, _>(provider, #factory)
                }
            }
        } else {
            quote! {
                {
                    let #input = ::nject::ProvideInput::<'prov, #input_fn>::provide_input(provider);
                    #rest
                }
            }
        }
    })
}
