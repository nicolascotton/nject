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
