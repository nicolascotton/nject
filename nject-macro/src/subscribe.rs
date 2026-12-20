//! `#[subscribe(..)]` on modules and providers: their subscribers, as lists of types (see
//! `nject::__private::Subscribers` and `nject::__private::Subscriptions`).
//!
//! The subscribers a struct lists itself are a `Group` of the struct's hidden events struct (see
//! `own_events`), so that the lists of providers stay small types: publishing reads a group's
//! subscribers only if one of them subscribes to the event.
//!
//! Only with the `messaging` feature: without it, the attribute is an error saying so (see
//! `without_messaging`), and the lists aren't generated.

use crate::core::DeriveInput;
use proc_macro2::TokenStream;
use quote::{ToTokens, quote, quote_spanned};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Attribute, Path, Token};

/// The struct attributes that `#[module]` or `#[provider]` bundles for its derive (see
/// `DeriveInput::pack_attrs`): `names`, and `subscribe` with the `messaging` feature.
pub(crate) fn bundled(names: &'static [&'static str]) -> &'static [&'static str] {
    if !cfg!(feature = "messaging") {
        return names;
    }
    match names {
        ["provide", "scope", "lazy"] => &["provide", "scope", "lazy", "subscribe"],
        ["export", "lazy"] => &["export", "lazy", "subscribe"],
        _ => unreachable!("the bundles of `#[module]` and `#[provider]`"),
    }
}

/// Without the `messaging` feature, removes the `#[subscribe]` attributes of `input`, and gives an
/// error for each, saying that they need the feature: else, Rust would only report an unknown
/// attribute.
pub(crate) fn without_messaging(input: &mut DeriveInput) -> TokenStream {
    if cfg!(feature = "messaging") {
        return TokenStream::new();
    }
    input
        .take_attrs("subscribe")
        .iter()
        .map(|attr| {
            syn::Error::new_spanned(
                attr,
                "`#[subscribe]` needs the `messaging` feature of nject: add `features = [\"messaging\"]` to its dependency",
            )
            .to_compile_error()
        })
        .collect()
}

/// The bundles of a struct that is both a module and a provider (see `DeriveInput::pack_attrs`): the
/// attribute macro running first takes `#[subscribe]` into its own.
const BUNDLES: [&str; 2] = ["__nject_exports", "__nject_sources"];

/// The subscribers that `#[subscribe(..)]` lists, in the order written, wherever the attribute is:
/// on the struct, or in the bundle of either role. A subscriber listed twice is an error: it would
/// run twice for each event.
pub(crate) fn subscriptions(attrs: &[Attribute]) -> syn::Result<Vec<Path>> {
    let mut paths = Vec::new();
    listed(attrs, &mut paths)?;
    let mut seen = std::collections::HashSet::new();
    for path in &paths {
        let name = path.to_token_stream().to_string();
        if !seen.insert(name) {
            return Err(syn::Error::new_spanned(
                path,
                "this subscriber is already listed: it would run twice for each event",
            ));
        }
    }
    Ok(paths)
}

fn listed(attrs: &[Attribute], paths: &mut Vec<Path>) -> syn::Result<()> {
    for attr in attrs {
        if attr.path().is_ident("subscribe") {
            let list = attr.parse_args_with(Punctuated::<Path, Token![,]>::parse_terminated)?;
            if list.is_empty() {
                return Err(syn::Error::new(
                    attr.span(),
                    "`#[subscribe(..)]` lists functions marked `#[subscriber]`: `#[subscribe(on_signup, on_login)]`",
                ));
            }
            paths.extend(list);
        } else if BUNDLES.iter().any(|b| attr.path().is_ident(b)) {
            listed(&attr.parse_args_with(Attribute::parse_outer)?, paths)?;
        }
    }
    Ok(())
}

/// The list of `lists` (types of lists), then of the struct's own subscribers, if it lists any:
/// the `Group` of its events struct `key` (see `own_events`). Balanced `Both`s, so that the depth
/// of the types grows with the logarithm of their number.
///
/// A list is never another list alone, a projection: given through a param bound to it (see
/// `list_impl`), rustc couldn't prove the param `Sized` before normalizing the projection, which
/// needs that param in turn. With `Nil`, which publishing leaves out, it is a `Both`.
pub(crate) fn list(lists: Vec<TokenStream>, own: &[Path], key: &syn::Ident) -> TokenStream {
    match (&lists[..], own) {
        ([list], []) => quote! { ::nject::__private::Both<#list, ::nject::__private::Nil> },
        _ => raw_list(lists, own, key),
    }
}

/// `list`, which can be another list alone: for a list that is part of another type.
pub(crate) fn raw_list(lists: Vec<TokenStream>, own: &[Path], key: &syn::Ident) -> TokenStream {
    let group = (!own.is_empty()).then(|| quote! { ::nject::__private::Group<#key> });
    tree(&lists.into_iter().chain(group).collect::<Vec<_>>())
}

fn tree(leaves: &[TokenStream]) -> TokenStream {
    match leaves {
        [] => quote! { ::nject::__private::Nil },
        [leaf] => leaf.clone(),
        _ => {
            let (left, right) = leaves.split_at(leaves.len() / 2);
            let (left, right) = (tree(left), tree(right));
            quote! { ::nject::__private::Both<#left, #right> }
        }
    }
}

/// The struct `key`, giving the events of the subscribers `own` in one array, and their list (see
/// `nject::__private::Events`). Subscribers aren't generic: neither is it, even for a generic
/// module or provider. It is public, though hidden: the type of a publish names it, and Rust
/// rejects a type naming a private one where it isn't visible (ex: publishing in another crate).
///
/// Computing the array also checks, where they are listed, that the subscribers are functions
/// marked `#[subscriber]`: else, publishing would report it. A constant checks that no subscriber
/// is listed twice by different paths (ex: `on_signup` and `crate::accounts::on_signup`), which
/// `subscriptions` can't tell from their text.
pub(crate) fn own_events(key: &syn::Ident, own: &[Path]) -> TokenStream {
    if own.is_empty() || !cfg!(feature = "messaging") {
        return TokenStream::new();
    }
    let events = own.iter().map(|path| {
        quote_spanned! {path.span()=> ::nject::__private::event_id::<#path<'static>>() }
    });
    let subs = own
        .iter()
        .map(|path| quote_spanned! {path.span()=> ::nject::__private::Sub<#path<'static>> })
        .collect::<Vec<_>>();
    let list = tree(&subs);
    let distinct = (own.len() > 1).then(|| {
        let ids = own.iter().map(|path| {
            quote_spanned! {path.span()=> ::nject::__private::subscriber_id::<#path<'static>>() }
        });
        quote! { const _: () = ::nject::__private::distinct(&[#(#ids),*]); }
    });
    quote! {
        #[doc(hidden)]
        #[allow(non_camel_case_types, dead_code)]
        pub struct #key;

        impl ::nject::__private::Events for #key {
            const EVENTS: &'static [::core::any::TypeId] = &[#(#events),*];
            type List = #list;
        }

        #distinct
    }
}

/// The events struct of the subscribers that the module (`module`) or the provider `ident` lists
/// itself (see `own_events`). A struct that is both has one for each role.
pub(crate) fn events_key(ident: &syn::Ident, module: bool) -> syn::Ident {
    let role = if module { "module" } else { "provider" };
    quote::format_ident!("__nject_{}_events_{}", role, ident)
}

/// The impl of `Subscribers` or `Subscriptions` (`list_trait`) for `self_type`, for every event
/// `event`, giving `list` through a param bound to it (see `nject::__private::Itself`).
pub(crate) fn list_impl(
    list_trait: TokenStream,
    self_type: &TokenStream,
    generic_params: &[&syn::GenericParam],
    event: &syn::Ident,
    bounds: &[TokenStream],
    where_predicates: &TokenStream,
    list: &TokenStream,
) -> TokenStream {
    if !cfg!(feature = "messaging") {
        return TokenStream::new();
    }
    let names = quote! { #self_type #(#generic_params)* #list };
    let param = crate::core::fresh_ident(quote::format_ident!("NjectList"), &names);
    quote! {
        impl<#(#generic_params,)* #event, #param> ::nject::__private::#list_trait<#event> for #self_type
            where #list: ::nject::__private::Itself<Itself = #param>, #(#bounds)* #where_predicates
        {
            type List = #param;
        }
    }
}

/// The impl of `Subscribers` (`list_trait`) or `Subscriptions` without subscribers, for `self_type`:
/// what a module or provider whose attributes are invalid gets, so that publishing adds no
/// misleading errors.
pub(crate) fn empty_impl(
    list_trait: TokenStream,
    self_type: &TokenStream,
    generic_params: &[&syn::GenericParam],
    where_predicates: &TokenStream,
) -> TokenStream {
    if !cfg!(feature = "messaging") {
        return TokenStream::new();
    }
    let event = event_param(&quote! { #self_type #(#generic_params)* });
    quote! {
        impl<#(#generic_params,)* #event> ::nject::__private::#list_trait<#event> for #self_type
            where #where_predicates
        {
            type List = ::nject::__private::Nil;
        }
    }
}

/// The param of the event in the impls of `Subscribers` and `Subscriptions`, not shadowing a name
/// of `tokens`.
pub(crate) fn event_param(tokens: &TokenStream) -> syn::Ident {
    crate::core::fresh_ident(quote::format_ident!("NjectEvent"), tokens)
}

/// The list of the imported module `ty`, for the event `event`: its `Subscribers`, and their bounds.
pub(crate) fn module_list(ty: &TokenStream, event: &syn::Ident) -> (TokenStream, TokenStream) {
    let as_module = quote! { ::nject::__private::AsModule<#event> };
    let module = quote! { <#ty as #as_module>::Module };
    let subscribers = quote! { ::nject::__private::Subscribers<#event> };
    (
        quote! { <#module as #subscribers>::List },
        quote! {
            #ty: #as_module,
            #module: #subscribers,
        },
    )
}
