//! A local source has two representations: a cheap record for selection and a typed leaf
//! for iteration. Keep their type, numbering and lifetime rules together.

use crate::core::{borrow_fn, is_long_ref};
use proc_macro2::TokenStream;
use quote::quote;

pub(crate) struct Source {
    ty: TokenStream,
    number: usize,
    long: bool,
    lazy: bool,
}

impl Source {
    pub fn new(ty: TokenStream, number: usize, lazy: bool) -> Self {
        let long = syn::parse2::<syn::Type>(ty.clone()).is_ok_and(|t| is_long_ref(&t));
        Self {
            ty: borrow_fn(ty),
            number,
            long,
            lazy,
        }
    }

    pub fn leaf(&self) -> TokenStream {
        let Self {
            ty,
            number,
            long,
            lazy,
        } = self;
        let leaf = if *lazy {
            quote!(LazyLeaf)
        } else if *long {
            quote!(LongLeaf)
        } else {
            quote!(Leaf)
        };
        quote!(::nject::__private::#leaf<#ty, #number>)
    }

    fn record(&self) -> TokenStream {
        let Self {
            ty,
            number,
            long,
            lazy,
        } = self;
        quote! { ::nject::__private::Record {
            id: ::nject::__private::value_id::<#ty, &'prov ()>(),
            number: #number,
            long: #long,
            lazy: #lazy,
            names_borrow: ::nject::__private::names_borrow::<#ty, &'prov ()>(),
        } }
    }
}

/// Give LLVM a flat switch for dense groups. It speeds up both `nth` and ordinary
/// loops; cap the switch at the largest benchmarked scale to bound code growth.
/// Spelling is only a heuristic: the typed count must prove that every leaf matches.
pub(crate) fn dense_access(
    sources: &[Source],
    tree: &TokenStream,
    iter: &TokenStream,
    args: &TokenStream,
) -> (TokenStream, TokenStream) {
    let count = sources.len();
    if !(32..=1024).contains(&count) {
        return (quote!(), quote!());
    }
    let first = sources[0].ty.to_string();
    if !sources.iter().all(|source| source.ty.to_string() == first) {
        return (quote!(), quote!());
    }
    let leaves = sources.iter().map(Source::leaf).collect::<Vec<_>>();
    let indices = 0..count;
    let bounds = quote!(#(#leaves: #iter,)*);
    let access = quote! {
        if <#tree as #iter>::COUNT == #count {
            return match index {
                #(#indices => <#leaves as #iter>::nth(#args, 0),)*
                _ => ::core::option::Option::None,
            };
        }
    };
    (bounds, access)
}

pub(crate) fn records(
    sources: &[Source],
    ty: &TokenStream,
    params: &[impl quote::ToTokens],
    predicates: &TokenStream,
    owner: Option<&TokenStream>,
) -> TokenStream {
    if sources.len() <= 1 {
        return quote!();
    }
    let records = sources.iter().map(|source| match owner {
        Some(owner) => crate::provider::replace_self(source.record(), owner, None),
        None => source.record(),
    });
    quote! {
        impl<'prov, #(#params,)*> ::nject::__private::Records<&'prov ()> for #ty where #predicates {
            const VALUES: &'static [::nject::__private::Record] = &[#(#records),*];
        }
    }
}
