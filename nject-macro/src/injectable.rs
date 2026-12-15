use crate::core::{
    DeriveInput, InjectExpr, all_item, borrow_fn, error, fresh_ident, input_binding, input_bound,
    rename_lifetime, uses_params,
};
use crate::lazy::{is_lazy, uninit};
use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::{Expr, GenericParam, Ident, PatType};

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
    // A `#[lazy]` field without a factory is created empty: its value is created on first use.
    let lazy = fields.iter().map(is_lazy).collect::<Vec<_>>();
    let value = |i: usize, attr: &Option<InjectExpr>| match attr {
        Some(attr) => factory_body(&generic_params, &provider_param, &attr.inputs, &attr.body),
        None if lazy[i] => uninit(types[i]),
        None => quote! { provider.provide() },
    };
    let creation_output = match keys.is_empty() && !types.is_empty() {
        true => {
            let items = attributes.iter().enumerate().map(|(i, a)| value(i, a));
            quote! { #ident(#(#items),*) }
        }
        false => {
            let items = keys.iter().zip(&attributes).enumerate().map(|(i, (k, a))| {
                let value = value(i, a);
                quote! { #k: #value }
            });
            quote! { #ident { #(#items),* } }
        }
    };
    // The fields are provided as is, the factory inputs through `ProvideInput` (see `borrow_fn`).
    let mut bounds = Vec::<_>::with_capacity(types.len());
    for (i, (t, a)) in types.iter().zip(&attributes).enumerate() {
        if let Some(attr) = a {
            for input in &attr.inputs {
                bounds.push(input_bound(input, &quote! { 'prov }));
            }
        } else if lazy[i] {
            continue;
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
/// `&Wrapper<T>`). An `All<T>` input is an `nject::Iter` over the provider (of type
/// `provider_ty`), which doesn't need it.
pub(crate) fn factory_body(
    params: &[&GenericParam],
    provider_ty: &Ident,
    inputs: &[PatType],
    body: &Expr,
) -> TokenStream {
    inputs.iter().rev().fold(quote! { #body }, |rest, input| {
        let input_fn = borrow_fn(input.ty.to_token_stream());
        if all_item(&input.ty).is_none() && uses_params(params, &input.ty) {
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
            let binding = input_binding(
                input,
                &quote! { provider },
                &provider_ty.to_token_stream(),
                &quote! { 'prov },
            );
            quote! {
                {
                    #binding
                    #rest
                }
            }
        }
    })
}
