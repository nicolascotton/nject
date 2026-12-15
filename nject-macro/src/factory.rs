//! Requests with special factory syntax. `All<T>` binds an iterator (never a collection or
//! erased iterator). `Previous<T>` makes the existing same-output decorator rule explicit.

use crate::core::{borrow_fn, input_request};
use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::{GenericArgument, PatType, PathArguments, Type};

/// The `T` of `name<T>` or `nject::name<T>`. Looks through parentheses and the invisible group of
/// a `macro_rules!` type fragment (`$t:ty`): both are the type they contain. The generated code
/// checks that the name is nject's (see `nject::__private::IsAll`): another path (ex:
/// `self::All<T>`) is an ordinary type. To keep a type spelled like a marker as written, wrap it in
/// `::nject::__private::Verbatim` (see `crate::lazy`).
pub(crate) fn marker<'a>(ty: &'a Type, name: &str) -> Option<&'a Type> {
    let path = match ty {
        Type::Path(path) => path,
        Type::Group(group) => return marker(&group.elem, name),
        Type::Paren(paren) => return marker(&paren.elem, name),
        _ => return None,
    };
    let segments = &path.path.segments;
    let in_nject = |s: &syn::PathSegment| s.ident == "nject" && s.arguments.is_empty();
    let named = match segments.len() {
        1 => path.path.leading_colon.is_none(),
        2 => in_nject(&segments[0]),
        _ => false,
    };
    let last = segments.last()?;
    if path.qself.is_some() || !named || last.ident != name {
        return None;
    }
    let PathArguments::AngleBracketed(args) = &last.arguments else {
        return None;
    };
    if let Some(GenericArgument::Type(t)) = args.args.first()
        && args.args.len() == 1
    {
        Some(t)
    } else {
        None
    }
}

pub(crate) fn all(input: &PatType) -> Option<TokenStream> {
    marker(&input.ty, "All").map(|t| borrow_fn(t.to_token_stream()))
}

/// An explicitly named lifetime can outlive the temporary provider of a field.
/// Such collections must borrow the provider constructing the struct instead.
pub(crate) fn borrows_outer(f: &TokenStream, params: &[&syn::GenericParam]) -> bool {
    params.iter().any(|p| {
        matches!(p, syn::GenericParam::Lifetime(l)
        if crate::core::names_lifetime(f.clone(), &l.lifetime.ident.to_string()))
    })
}

pub(crate) fn binding(input: &PatType) -> TokenStream {
    if marker(&input.ty, "All").is_some() {
        let PatType { attrs, pat, .. } = input;
        quote!(#(#attrs)* #pat)
    } else {
        input.to_token_stream()
    }
}

pub(crate) fn item(f: &TokenStream, lifetime: &TokenStream) -> TokenStream {
    quote!(<#f as ::nject::__private::OfBorrow<&#lifetime ()>>::Value)
}

pub(crate) fn iter(f: &TokenStream, provider: &TokenStream, ty: &TokenStream) -> TokenStream {
    let item = item(f, &quote!('_));
    quote!(::nject::Iter::<'_, #ty, #item>::new(#provider))
}

pub(crate) struct Argument {
    pub binding: TokenStream,
    pub kind: Kind,
}

pub(crate) enum Kind {
    One(TokenStream),
    All(TokenStream),
}

impl Kind {
    pub fn new(input: &PatType) -> Self {
        match all(input) {
            Some(f) => Self::All(f),
            None => Self::One(input_request(input.ty.to_token_stream())),
        }
    }
}

impl Argument {
    pub fn new(input: &PatType) -> Self {
        Self {
            binding: binding(input),
            kind: Kind::new(input),
        }
    }
}
