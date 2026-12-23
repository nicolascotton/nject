//! Build the provider's lookup and iteration trees and implement their typed factories.
use super::{LazyEntry, ProvideEntry, body, imports::ImportedModule, replace_self};
use crate::core::{
    RequestBounds, borrow_fn, fresh_ident, is_long_ref, request_bound, request_value,
    shorten_shared_ref, shorten_shared_ref_to_borrow, uses_params,
};
use crate::factory::{self, Kind};
use crate::source::{self, Source};
use proc_macro2::{Span, TokenTree};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::{GenericParam, Ident, Lifetime, Token, Type, punctuated::Punctuated, spanned::Spanned};

/// A provider's sources: imports, then `#[provide]`s, numbered from 1. The source trees can
/// name private types: use them in bounds and bodies only, not as public associated types.
///
/// Without modules and `#[provide]`s, nothing to select: the provider implements `Provider`
/// directly, for its injectable types. Its compile errors then show the bound that fails more
/// often (ex: a module that `init!` must list before another).
pub(crate) fn gen_sources(
    ident: &Ident,
    provider_generics: &[&GenericParam],
    provider_type: &proc_macro2::TokenStream,
    where_predicates: &proc_macro2::TokenStream,
    modules: &[ImportedModule],
    entries: &[ProvideEntry],
) -> proc_macro2::TokenStream {
    let types = entries.iter().map(|e| &e.ty);
    let module_tys = modules.iter().map(|m| &m.ty);
    let names = quote! { #provider_type #(#provider_generics)* #where_predicates #(#module_tys)* #(#types)* };
    let requested = fresh_ident(format_ident!("Njecty"), &names);
    let out = fresh_ident(format_ident!("nject_out"), &names);
    let short = Lifetime::new(&format!("'{out}"), out.span());
    let request = fresh_ident(format_ident!("NjectRequest"), &names);
    // The impls are hidden from the docs: their bounds name the provider's private sources, and
    // the documented `provide` and `iter` methods require them.
    let injectable_impl = |trait_ref: proc_macro2::TokenStream,
                           method: proc_macro2::TokenStream| {
        quote! {
            #[doc(hidden)]
            impl<'prov, #(#provider_generics,)* #requested> #trait_ref for #provider_type
                where #requested: ::nject::Injectable<'prov, #provider_type>, #where_predicates
            {
                #[inline]
                fn #method(&'prov self) -> #requested {
                    <#requested as ::nject::Injectable<'prov, #provider_type>>::inject(self)
                }
            }
        }
    };
    if modules.is_empty() && entries.is_empty() {
        // No source: the value injected with the provider (see `nject::__private::KeyOf`).
        let provider = injectable_impl(
            quote! { ::nject::Provider<'prov, #requested> },
            quote! { provide },
        );
        return quote! {
            #provider

            #[doc(hidden)]
            impl<'prov, #(#provider_generics,)* #requested> ::nject::Iterable<'prov,#requested> for #provider_type where #where_predicates {
                type Iter = ::nject::Iter<'prov,Self,#requested> where Self:'prov;
                const LEN: usize = 0;
                #[inline]
                fn iter(&'prov self) -> Self::Iter { ::nject::Iter::new(self) }
            }

            #[doc(hidden)]
            impl<'prov, #(#provider_generics,)* #request> ::nject::__private::KeyOf<#request, &'prov ()> for #provider_type
                where #where_predicates
            {
                type K = (::nject::__private::Bool<false>, ::nject::__private::At<0>, ::nject::__private::Bool<false>, ::nject::__private::At<0>);
            }
        };
    }
    let numbers = (1..=modules.len() + entries.len())
        .map(proc_macro2::Literal::usize_unsuffixed)
        .collect::<Vec<_>>();
    let (module_numbers, provide_numbers) = numbers.split_at(modules.len());
    // `AsModule<&'prov ()>` names `'prov`: a bound naming no param of the impl would be checked
    // where the provider is declared, adding misleading errors for an import that isn't a module.
    // `&'prov Self` would require the provider to outlive `'prov`, which a bound for every provider
    // borrow (`for<'p>`, ex: in generic code) only satisfies with a `'static` provider.
    let module_impls = modules.iter().zip(module_numbers).map(
        |(ImportedModule { ty: module, path, .. }, number)| {
            quote! {
                impl<'prov, #(#provider_generics,)* #requested> ::nject::__private::ProvideAt<'prov, #requested, ::nject::__private::At<#number>> for #provider_type
                    where
                        #where_predicates
                        #module: ::nject::__private::AsModule<&'prov ()>,
                        <#module as ::nject::__private::AsModule<&'prov ()>>::Module: ::nject::__private::ModuleProvide<'prov, #requested, #provider_type, ::nject::__private::Number<#number>>,
                {
                    #[inline]
                    fn provide_at(&'prov self) -> #requested {
                        <<#module as ::nject::__private::AsModule<&'prov ()>>::Module as ::nject::__private::ModuleProvide<'prov, #requested, #provider_type, ::nject::__private::Number<#number>>>::module_provide(
                            <#module as ::nject::__private::AsModule<&'prov ()>>::as_module(&self.#path),
                            self,
                        )
                    }
                }

                // For the temporary providers of the structs it creates: a long reference for the
                // borrow (see `nject::__private::LongLeaf`).
                impl<'prov, #(#provider_generics,)* #requested> ::nject::__private::ProvideAtBorrow<'prov, #requested, ::nject::__private::At<#number>> for #provider_type
                    where
                        #where_predicates
                        #module: ::nject::__private::AsModule<&'prov ()>,
                        <#module as ::nject::__private::AsModule<&'prov ()>>::Module: ::nject::__private::ModuleProvideShort<'prov, #requested, #provider_type, ::nject::__private::Number<#number>>,
                {
                    #[inline]
                    fn provide_at_borrow(&'prov self) -> #requested {
                        <<#module as ::nject::__private::AsModule<&'prov ()>>::Module as ::nject::__private::ModuleProvideShort<'prov, #requested, #provider_type, ::nject::__private::Number<#number>>>::module_provide_short(
                            <#module as ::nject::__private::AsModule<&'prov ()>>::as_module(&self.#path),
                            self,
                        )
                    }
                }
            }
        },
    );
    // A body using the provider gets its view at its position (see
    // `nject::__private::SelfInProvideBody`).
    let view = Ident::new("__nject_self", Span::call_site());
    let bodies = entries
        .iter()
        .zip(provide_numbers)
        .map(
            |(
                ProvideEntry {
                    ty, body, inputs, ..
                },
                number,
            )| {
                let mut calls = body::Calls::default();
                let local = body::local_items(body.clone(), false);
                let body = body::rewrite(body.clone(), &view, &mut calls);
                if local && !calls.requests.is_empty() {
                    calls.opaque = true;
                    calls.requests.clear();
                }
                let own = borrow_fn(ty.clone());
                let ty = quote!(::nject::__private::SelfInProvideBody<Self, #own, #number>);
                let mut predicates = proc_macro2::TokenStream::new();
                for (iterate, item) in &calls.requests {
                    let tr = if *iterate {
                        quote!(::nject::Iterable)
                    } else {
                        quote!(::nject::Provider)
                    };
                    predicates.extend(quote!(#ty: #tr<'prov,#item>,));
                }
                let viewed = calls.opaque || !calls.requests.is_empty();
                let body = if viewed {
                    quote!(let #view = <#ty>::of(self); #body)
                } else {
                    body
                };
                (
                    body,
                    viewed || inputs.iter().any(|a| matches!(a.kind, Kind::All(_))),
                    calls.opaque,
                    predicates,
                )
            },
        )
        .collect::<Vec<_>>();
    // Then the provider gives its sources to its views too, resolving their factory inputs with
    // the view requesting them (see `nject::__private::ProvideVia`).
    let viewed = bodies.iter().any(|(_, uses_self, ..)| *uses_self);
    // Rustc can check cycles among typed calls. Each opaque body starts a new section:
    // an edge crossing it must go backwards, even through an injectable or a lazy field.
    let mut last_opaque = None;
    let requester = fresh_ident(format_ident!("NjectRequester"), &names);
    let limit = fresh_ident(format_ident!("NJECT_LIMIT"), &names);
    let requester_value = Ident::new("__nject_requester", Span::mixed_site());
    let provide_impls = entries.iter().zip(provide_numbers).zip(&bodies).map(
        |((ProvideEntry { ty, inputs, lazy, .. }, number), (body, uses_self, opaque, body_bounds))| {
            // An input asking for the type of its `#[provide]` gets the source before it (see
            // `nject::__private::Previous`).
            let own = borrow_fn(ty.clone());
            let requests = inputs
                .iter()
                .map(|arg| match &arg.kind {
                    Kind::One(request) => Kind::One(quote! { ::nject::__private::Previous<#request, #own, ::nject::__private::Number<#number>> }),
                    Kind::All(f) => Kind::All(f.clone()),
                })
                .collect::<Vec<_>>();
            let parsed = syn::parse2::<Type>(ty.clone()).ok();
            // Compile the factory once, including any local statics. For lazy fields the method
            // returns T, and both the call and its input requests run inside `get_or_init`.
            let method = format_ident!("__nject_provide_{}", number.to_string());
            let params = (0..requests.len())
                .map(|i| Ident::new(&format!("__nject_input_{i}"), Span::mixed_site()))
                .collect::<Vec<_>>();
            let body_method = (viewed && !matches!(lazy, Some(LazyEntry::Root { .. }))).then(|| {
                let result = match (lazy, &parsed) {
                    (Some(LazyEntry::Field(..)), Some(Type::Reference(r))) => r.elem.to_token_stream(),
                    _ => ty.clone(),
                };
                let bindings = inputs.iter().map(|arg| &arg.binding);
                let types = requests.iter().map(|arg| match arg {
                    Kind::One(request) => quote!(<#request as ::nject::__private::Request<&'prov ()>>::Value),
                    Kind::All(f) => {
                        let ty = factory::item(f, &quote!('prov));
                        quote!(::nject::Iter<'prov, impl ::nject::Iterable<'prov, #ty>, #ty>)
                    }
                });
                quote! {
                    impl<#(#provider_generics),*> #provider_type
                        where #where_predicates
                    {
                        #[doc(hidden)]
                        #[inline]
                        fn #method<'prov>(&'prov self, #(#params: #types),*) -> #result where #body_bounds {
                            #(let #bindings = #params;)*
                            #body
                        }
                    }
                }
            });
            // A lazy input uses all the owner's sources, but if requested from a view must
            // preserve that view's limit on calls to bodies using `self` (see `OwnerView`).
            let lazy_inputs = matches!(lazy, Some(LazyEntry::Field(..))) && !inputs.is_empty();
            let (via_params, via_ty) = if lazy_inputs {
                (
                    quote! { #requester, const #limit: usize },
                    quote! { ::nject::__private::SelfInProvideBody<Self, #requester, #limit> },
                )
            } else {
                (quote! { #requester }, quote! { #requester })
            };
            if *opaque {
                last_opaque = Some(number);
            }
            let reach = last_opaque.filter(|_| *uses_self).map(|boundary| {
                let span = parsed.as_ref().map_or_else(Span::call_site, Spanned::span);
                quote_spanned! {span=>
                    #via_ty: ::nject::__private::Reach<#boundary>,
                    <#via_ty as ::nject::__private::Reach<#boundary>>::Before: ::nject::__private::WrittenBefore,
                }
            });
            // The impl giving the value, and the impl for the borrow for a long reference (see
            // `nject::__private::LongLeaf`): `ProvideAt` for the provider itself, resolving the
            // inputs with `self`, or with `via`, `ProvideVia` for its views, resolving them with
            // the view requesting the value.
            let impls = |via: bool| {
                // A `#[lazy]` value is resolved by the provider, rather than by the view requesting
                // it (see `LazyEntry`).
                let (value, value_ty) = match (via, lazy) {
                    (true, _) if lazy_inputs => (
                        quote! { ::nject::__private::OwnerView::<Self, #limit>::of(self) },
                        quote! { ::nject::__private::OwnerView<Self, #limit> },
                    ),
                    (true, None) => (requester_value.to_token_stream(), requester.to_token_stream()),
                    _ => (quote! { self }, quote! { Self }),
                };
                let all_ty = quote!(::nject::__private::SelfInProvideBody<Self,#own,#number>);
                let all_value = quote!(<#all_ty>::of(self));
                let mut bounds = RequestBounds::new(&names);
                let mut collections = proc_macro2::TokenStream::new();
                let values = requests
                    .iter()
                    .map(|request| match request {
                        Kind::One(r) => {
                            bounds.add(&value_ty, r, &quote!('prov));
                            request_value(r, &value, &value_ty)
                        }
                        Kind::All(f) => {
                            let item = factory::item(f, &quote!('prov));
                            let key = quote!(<#own as ::nject::__private::LeafIs<#item, &'prov ()>>::Found);
                            let sequence = quote!(::nject::__private::Collection<'prov, #item, #value_ty, #all_ty>);
                            collections.extend(quote!(#key: #sequence,));
                            quote!(<#key as #sequence>::collection(#value, #all_value))
                        }
                    })
                    .collect::<Vec<_>>();
                let body = if viewed {
                    quote! { self.#method(#(#values),*) }
                } else {
                    let bindings = inputs.iter().map(|arg| &arg.binding);
                    quote! {
                        #(let #bindings = #values;)*
                        #body
                    }
                };
                let body = match lazy {
                    Some(LazyEntry::Field(path, span)) => crate::lazy::value(path, *span, body),
                    _ => body,
                };
                let (key_params, bounds) = (bounds.params(), bounds.predicates());
                let bounds = quote!(#bounds #collections);
                let key = quote! { ::nject::__private::At<#number> };
                let (generics, key, param, predicates) = match via {
                    true => {
                        let pattern = match requests.is_empty() || lazy.is_some() {
                            true => quote! { _ },
                            false => requester_value.to_token_stream(),
                        };
                        (
                            quote! { #(#provider_generics,)* #key_params #via_params },
                            quote! { #key, #via_ty },
                            quote! { , #pattern: &'prov #via_ty },
                            reach.clone(),
                        )
                    }
                    false => (
                        quote! { #(#provider_generics,)* #key_params },
                        key,
                        quote! {},
                        None,
                    ),
                };
                let (provide, provide_fn) = match via {
                    true => (format_ident!("ProvideVia"), format_ident!("provide_via")),
                    false => (format_ident!("ProvideAt"), format_ident!("provide_at")),
                };
                let (provide_borrow, provide_borrow_fn) = (
                    format_ident!("{provide}Borrow"),
                    format_ident!("{provide_fn}_borrow"),
                );
                let (output_param, outlives, output_ty, result) = match &parsed {
                    Some(parsed) => shorten_shared_ref(parsed, body.clone(), &short),
                    None => (quote! {}, quote! {}, ty.clone(), body.clone()),
                };
                // Ask the root for the actual output lifetime. A bound naming `&'prov T`
                // would require T: 'prov even where the scope only gives a shorter reference.
                let (bounds, result) = match lazy {
                    Some(LazyEntry::Root { provider_type, number, path }) => {
                        let provide_at = quote! {
                            ::nject::__private::ProvideAt<'prov, #output_ty, ::nject::__private::At<#number>>
                        };
                        (
                            quote! { #provider_type: #provide_at, },
                            quote! { <#provider_type as #provide_at>::provide_at(self.#path) },
                        )
                    }
                    _ => (bounds, result),
                };
                let borrow_impl = parsed.as_ref().filter(|p| is_long_ref(p)).map(|parsed| {
                    let (output_param, outlives, output_ty, result) =
                        shorten_shared_ref_to_borrow(parsed, body.clone(), &short);
                    quote! {
                        impl<'prov, #output_param #generics> ::nject::__private::#provide_borrow<'prov, #output_ty, #key> for #provider_type
                            where #outlives #where_predicates #bounds #predicates #body_bounds
                        {
                            #[inline]
                            fn #provide_borrow_fn(&'prov self #param) -> #output_ty {
                               #result
                            }
                        }
                    }
                });
                quote! {
                    impl<'prov, #output_param #generics> ::nject::__private::#provide<'prov, #output_ty, #key> for #provider_type
                        where #outlives #where_predicates #bounds #predicates #body_bounds
                    {
                        #[inline]
                        fn #provide_fn(&'prov self #param) -> #output_ty {
                           #result
                        }
                    }

                    #borrow_impl
                }
            };
            let (provided, via) = (impls(false), viewed.then(|| impls(true)));
            quote! {
                #body_method
                #provided
                #via
            }
        },
    );
    // The imports, for the views: their exports resolve their inputs with the view requesting them.
    let module_via_impls = modules.iter().zip(module_numbers).filter(|_| viewed).map(
        |(ImportedModule { ty: module, path, .. }, number)| {
            let as_module = quote! { <#module as ::nject::__private::AsModule<&'prov ()>> };
            let provide = quote! { ::nject::__private::ModuleProvide<'prov, #requested, #requester, ::nject::__private::Number<#number>> };
            let provide_short = quote! { ::nject::__private::ModuleProvideShort<'prov, #requested, #requester, ::nject::__private::Number<#number>> };
            quote! {
                impl<'prov, #(#provider_generics,)* #requested, #requester> ::nject::__private::ProvideVia<'prov, #requested, ::nject::__private::At<#number>, #requester> for #provider_type
                    where
                        #where_predicates
                        #module: ::nject::__private::AsModule<&'prov ()>,
                        #as_module::Module: #provide,
                {
                    #[inline]
                    fn provide_via(&'prov self, #requester_value: &'prov #requester) -> #requested {
                        <#as_module::Module as #provide>::module_provide(#as_module::as_module(&self.#path), #requester_value)
                    }
                }

                impl<'prov, #(#provider_generics,)* #requested, #requester> ::nject::__private::ProvideViaBorrow<'prov, #requested, ::nject::__private::At<#number>, #requester> for #provider_type
                    where
                        #where_predicates
                        #module: ::nject::__private::AsModule<&'prov ()>,
                        #as_module::Module: #provide_short,
                {
                    #[inline]
                    fn provide_via_borrow(&'prov self, #requester_value: &'prov #requester) -> #requested {
                        <#as_module::Module as #provide_short>::module_provide_short(#as_module::as_module(&self.#path), #requester_value)
                    }
                }

            }
        },
    );
    let modules_tree = crate::module::export_tree(
        &modules
            .iter()
            .zip(module_numbers)
            .map(|(ImportedModule { ty: module, .. }, number)| {
                quote! { ::nject::__private::ModuleLeaf<#module, #number> }
            })
            .collect::<Vec<_>>(),
    );
    let local = entries
        .iter()
        .enumerate()
        .map(|(i, entry)| Source::new(entry.ty.clone(), modules.len() + i + 1, false))
        .collect::<Vec<_>>();
    let provides_tree =
        crate::module::export_tree(&local.iter().map(Source::leaf).collect::<Vec<_>>());
    let sources = quote! { ::nject::__private::Node<#modules_tree, #provides_tree> };
    // The selection of a request, from the marker of the sources (see `nject::__private::Sources`).
    let marker = SourcesMarker::new(
        ident,
        provider_generics,
        where_predicates,
        provider_type,
        &modules
            .iter()
            .map(|m| m.ty.to_token_stream())
            .collect::<Vec<_>>(),
        entries.iter().map(|e| e.ty.clone()),
    );
    let marker_ty = &marker.ty;
    let selection_sources = if entries.len() <= 1 {
        sources.clone()
    } else {
        quote! {::nject::__private::Node<#modules_tree,::nject::__private::Table<#marker_ty>>}
    };
    let marker_sources = replace_self(selection_sources, provider_type, None);
    let (marker_params, marker_predicates) = (&marker.params, &marker.predicates);
    let marker_output = marker.declaration();
    let records_impl = source::records(
        &local,
        marker_ty,
        marker_params,
        marker_predicates,
        Some(provider_type),
    );
    let dep = quote! { ::nject::__private::Dep<#requested> };
    let provide_bound = request_bound(&quote! { Self }, &dep, &quote! { 'prov });
    let provide_value = request_value(&dep, &quote! { self }, &quote! { Self });
    // Iteration covers the sources in selection order, imports then `#[provide]`s: the last
    // value is the provided one. Putting the source tree in bounds (never associated types)
    // keeps private modules and types private. With only imports or only `#[provide]`s, that tree
    // is iterated alone: in a `Node` with an empty tree, rustc would report a missing dependency
    // of a single source as a missing source (see `nject::Iterable`).
    let iterated = match (modules.is_empty(), entries.is_empty()) {
        (false, true) => modules_tree.clone(),
        (true, false) => provides_tree.clone(),
        _ => sources.clone(),
    };
    let acc = fresh_ident(format_ident!("NjectAcc"), &names);
    let rev = fresh_ident(format_ident!("NJECT_REVERSE"), &names);
    let (nth_bounds, nth_body) = if modules.is_empty() {
        source::dense_access(
            &local,
            &iterated,
            &quote!(::nject::__private::IterateTree<'prov,#requested,Self>),
            &quote!(self),
        )
    } else {
        Default::default()
    };
    let iterable = quote! {
        #[doc(hidden)]
        impl<'prov, #(#provider_generics,)* #requested> ::nject::Iterable<'prov, #requested> for #provider_type
            where
                #iterated: ::nject::__private::IterateSources<'prov, Self, #requested>, #nth_bounds
                #where_predicates
        {
            type Iter
                = ::nject::Iter<'prov, Self, #requested>
            where
                Self: 'prov;

            #[inline]
            fn iter(&'prov self) -> Self::Iter {
                ::nject::Iter::new(self)
            }

            const LEN: usize = <#iterated as ::nject::__private::IterateSources<'prov, Self, #requested>>::LEN;

            #[inline]
            fn nth_value(&'prov self, index: usize) -> ::core::option::Option<#requested> {
                #nth_body
                <#iterated as ::nject::__private::IterateSources<'prov, Self, #requested>>::nth_value(self, index)
            }
            #[inline(always)]
            fn fold_values<#acc: ::nject::__private::Flow, const #rev: bool>(&'prov self, range: ::nject::__private::Traversal<#rev>, init: #acc, f: &mut impl ::core::ops::FnMut(#acc, #requested) -> #acc) -> #acc {
                <#iterated as ::nject::__private::IterateSources<'prov, Self, #requested>>::fold(self, range, init, f)
            }
        }
    };
    let own = fresh_ident(format_ident!("NjectOwn"), &names);
    let position = fresh_ident(format_ident!("NJECT_POSITION"), &names);
    let below_own = quote! { ::nject::__private::BelowOwn<#iterated, #own, #position> };
    let iterate_via = viewed.then(|| {
        quote! {
            #[doc(hidden)]
            impl<'prov, #(#provider_generics,)* #requested, #requester, #own, const #position: usize> ::nject::__private::IterateVia<'prov, #requested, #requester, #own, #position> for #provider_type
                where
                    #below_own: ::nject::__private::IterateSources<'prov, #requester, #requested>,
                    #where_predicates
            {
                const LEN: usize = <#below_own as ::nject::__private::IterateSources<'prov, #requester, #requested>>::LEN;

                #[inline]
                fn nth_via(#requester_value: &'prov #requester, index: usize) -> ::core::option::Option<#requested> {
                    <#below_own as ::nject::__private::IterateSources<'prov, #requester, #requested>>::nth_value(#requester_value, index)
                }
                #[inline(always)]
                fn fold_via<#acc: ::nject::__private::Flow, const #rev: bool>(#requester_value: &'prov #requester, range: ::nject::__private::Traversal<#rev>, init: #acc, f: &mut impl ::core::ops::FnMut(#acc, #requested) -> #acc) -> #acc {
                    <#below_own as ::nject::__private::IterateSources<'prov, #requester, #requested>>::fold(#requester_value, range, init, f)
                }
            }
        }
    });
    quote! {
        #(#module_impls)*
        #(#module_via_impls)*
        #(#provide_impls)*
        #iterable
        #iterate_via
        #marker_output

        #records_impl

        #[doc(hidden)]
        impl<'prov, #(#marker_params,)* #request> ::nject::__private::Sources<#request, &'prov ()> for #marker_ty
            where
                #request: ::nject::__private::Request<&'prov ()>,
                <#request as ::nject::__private::Request<&'prov ()>>::Bound: ::nject::__private::SelectBounded<#request, &'prov (), #marker_sources>,
                #marker_predicates
        {
            const SELECTION: ::nject::__private::Selection = <<#request as ::nject::__private::Request<&'prov ()>>::Bound as ::nject::__private::SelectBounded<#request, &'prov (), #marker_sources>>::SELECTION;
        }

        // The key of a request (see `nject::__private::KeyOf`): from the marker of the sources.
        #[doc(hidden)]
        impl<'prov, #(#provider_generics,)* #request> ::nject::__private::KeyOf<#request, &'prov ()> for #provider_type
            where
                #marker_ty: ::nject::__private::KeyFrom<#request, &'prov ()>,
                #where_predicates
        {
            type K = <#marker_ty as ::nject::__private::KeyFrom<#request, &'prov ()>>::K;
        }

        #[doc(hidden)]
        impl<'prov, #(#provider_generics,)* #requested> ::nject::Provider<'prov, #requested> for #provider_type
            where
                #provide_bound
                #where_predicates
        {
            #[inline]
            fn provide(&'prov self) -> #requested {
                #provide_value
            }
        }
    }
}

/// A marker type standing for the sources of a provider or a scope (see
/// `nject::__private::Sources`): the key of a request is built from its consts, which name neither
/// the provider's private types nor the generic params that its sources don't use. Generic code can
/// then select a source without bounds when the sources don't use the generic params. Its params
/// are the lifetimes of the provider, and the type and const params that its sources use, with
/// the bounds and `where` predicates naming no other param. It holds the provider type, or without
/// some of its params the module types, so that rustc infers the bounds that their types imply (ex:
/// `T: 'a` for `Module<'a, T>` holding a `&'a T`).
struct SourcesMarker {
    ident: Ident,
    /// The params, with their bounds.
    params: Vec<proc_macro2::TokenStream>,
    /// The fields of the declaration, using the params.
    phantoms: Vec<proc_macro2::TokenStream>,
    predicates: proc_macro2::TokenStream,
    ty: proc_macro2::TokenStream,
}

impl SourcesMarker {
    fn new(
        owner: &Ident,
        generics: &[&GenericParam],
        where_predicates: &proc_macro2::TokenStream,
        provider_type: &proc_macro2::TokenStream,
        module_types: &[proc_macro2::TokenStream],
        value_types: impl Iterator<Item = proc_macro2::TokenStream>,
    ) -> Self {
        let source_types = module_types
            .iter()
            .cloned()
            .chain(value_types)
            .map(|ty| syn::parse2::<Type>(replace_self(ty, provider_type, None)).ok())
            .collect::<Vec<_>>();
        let used = |param: &GenericParam| match param {
            GenericParam::Lifetime(_) => true,
            _ => source_types.iter().any(|ty| match (ty, param) {
                (Some(ty), GenericParam::Const(c)) => {
                    names_any(ty.to_token_stream(), &[c.ident.to_token_stream()])
                }
                (Some(ty), _) => uses_params(&[param], ty),
                // A type that doesn't parse may use any param.
                (None, _) => true,
            }),
        };
        let (kept, dropped): (Vec<&GenericParam>, Vec<&GenericParam>) =
            generics.iter().copied().partition(|p| used(p));
        let dropped_names = dropped.iter().map(|p| param_name(p)).collect::<Vec<_>>();
        let names_dropped = |tokens: proc_macro2::TokenStream| names_any(tokens, &dropped_names);
        let params = kept
            .iter()
            .map(|p| match names_dropped(p.to_token_stream()) {
                // Its bounds name a dropped param: without them.
                true => bare_param(p),
                false => p.to_token_stream(),
            })
            .collect::<Vec<_>>();
        let predicates = match dropped.is_empty() {
            true => where_predicates.clone(),
            false => {
                let parsed = syn::parse::Parser::parse2(
                    Punctuated::<syn::WherePredicate, Token![,]>::parse_terminated,
                    where_predicates.clone(),
                )
                .unwrap_or_default();
                let kept = parsed
                    .into_iter()
                    .filter(|p| !names_dropped(p.to_token_stream()));
                quote! { #(#kept,)* }
            }
        };
        let phantoms = match dropped.is_empty() {
            true => vec![quote! { *const #provider_type }],
            false => kept
                .iter()
                .filter_map(|p| match p {
                    GenericParam::Lifetime(l) => {
                        let lifetime = &l.lifetime;
                        Some(quote! { &#lifetime () })
                    }
                    GenericParam::Type(t) => {
                        let ident = &t.ident;
                        Some(quote! { *const #ident })
                    }
                    GenericParam::Const(_) => None,
                })
                .chain(module_types.iter().map(|ty| {
                    let ty = replace_self(ty.clone(), provider_type, None);
                    quote! { *const #ty }
                }))
                .collect(),
        };
        let ident = format_ident!("__NjectSources{}", owner);
        let keys = kept.iter().map(|p| param_name(p));
        let ty = quote! { #ident<#(#keys),*> };
        Self {
            ident,
            params,
            phantoms,
            predicates,
            ty,
        }
    }

    fn declaration(&self) -> proc_macro2::TokenStream {
        let (ident, params, phantoms) = (&self.ident, &self.params, &self.phantoms);
        let predicates = &self.predicates;
        let doc = format!(
            "The sources of `{}`, for the selection of its requests.",
            &ident.to_string()["__NjectSources".len()..]
        );
        quote! {
            #[doc = #doc]
            #[doc(hidden)]
            pub struct #ident<#(#params),*>(::core::marker::PhantomData<(#(#phantoms,)*)>)
                where #predicates;
        }
    }
}

/// The name of a generic param, as an argument (ex: `'a`, `T`, `N`).
fn param_name(param: &GenericParam) -> proc_macro2::TokenStream {
    match param {
        GenericParam::Lifetime(l) => l.lifetime.to_token_stream(),
        GenericParam::Type(t) => t.ident.to_token_stream(),
        GenericParam::Const(c) => c.ident.to_token_stream(),
    }
}

/// A generic param without bounds (an unsized type param is allowed).
fn bare_param(param: &GenericParam) -> proc_macro2::TokenStream {
    match param {
        GenericParam::Lifetime(l) => l.lifetime.to_token_stream(),
        GenericParam::Type(t) => {
            let ident = &t.ident;
            quote! { #ident: ?::core::marker::Sized }
        }
        GenericParam::Const(c) => {
            let (ident, ty) = (&c.ident, &c.ty);
            quote! { const #ident: #ty }
        }
    }
}

/// Whether tokens name one of `names` (params: identifiers or lifetimes), including in groups.
fn names_any(tokens: proc_macro2::TokenStream, names: &[proc_macro2::TokenStream]) -> bool {
    let names = names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    fn visit(tokens: proc_macro2::TokenStream, names: &[String]) -> bool {
        let mut after_apostrophe = false;
        tokens.into_iter().any(|token| {
            let found = match &token {
                TokenTree::Ident(i) => {
                    let name = match after_apostrophe {
                        true => format!("'{i}"),
                        false => i.to_string(),
                    };
                    names.contains(&name)
                }
                TokenTree::Group(g) => visit(g.stream(), names),
                _ => false,
            };
            after_apostrophe = matches!(&token, TokenTree::Punct(p) if p.as_char() == '\'');
            found
        })
    }
    visit(tokens, &names)
}
