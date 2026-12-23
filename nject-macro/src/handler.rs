//! `#[handler]`: makes a function the handler of the message it takes first.
//!
//! The function stays as written. The attribute adds a struct named like the function (in the type
//! namespace, which a function doesn't use), holding its dependencies: every argument after the
//! message. The struct is `#[injectable]`, so a provider creates it, and it is the
//! `nject::Handler` of the message, calling the function. The message's `nject::Message` impl
//! names it, so that a provider's `send` method finds it from the message's type.
//!
//! ```ignore
//! #[handler]
//! async fn complete(message: Complete, store: &Store) -> Result<(), Error> { ... }
//!
//! // Adds:
//! #[injectable]
//! pub struct complete<'h> {
//!     store: AtBorrow<'h, fn(&()) -> &Store>, // `&'h Store`
//! }
//! impl Message for Complete {
//!     type Handler<'h> = complete<'h>;
//! }
//! impl<'h> Handler<Complete> for complete<'h> {
//!     type Output = opaque!(Future<Output = AtBorrow<'h, fn(&()) -> Result<(), Error>>>);
//!     fn handle(self, message: Complete) -> Self::Output {
//!         complete(message, self.store)
//!     }
//! }
//! ```
//!
//! A dependency, or the output, is written as a function of the provider borrow (see
//! `nject::__private::AtBorrow`): Rust's elision then ties its elided lifetimes, including those
//! hidden in paths, to the borrow, as in the inputs of factories. The function's lifetime params
//! are renamed to the borrow too: the function is called with every dependency borrowed from the
//! same provider.
//!
//! A message can borrow: its lifetimes are params of the impls, apart from the provider borrow, and
//! the output names them. A handler can be generic over the types of its message: the struct and the
//! impls take the function's type and const params, with their bounds (see `Params`).
//!
//! The function can name one lifetime for several arguments, which the impls take at lifetimes of
//! their own (see `Tie`).
//!
//! `#[inject(..)]` on a dependency goes to its field, which the provider then creates with it, as
//! on the field of any `#[injectable]` struct, and so does a `#[cfg_attr]` applying only it: the
//! function keeps its other attributes.

mod attrs;
mod borrowed;
mod output;
mod params;
mod ties;

use crate::core::{elide_to_prov, fresh_ident, rename_lifetime};
pub(crate) use attrs::without_injects;
use attrs::{configures, is_inject, mentions_inject, shared_attrs};
use borrowed::Borrowed;
use output::{impl_trait, output_type};
use params::{Params, ensure_found_by_message};
use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{
    Attribute, FnArg, GenericParam, Ident, ItemFn, Lifetime, Pat, PatType, ReturnType, Safety, Type,
};
use ties::{Tie, ensure_ties_are_free};

/// What the attribute makes of the function.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// `#[handler]`: the handler of the message it takes first.
    Handler,
    /// `#[subscriber]`: a subscriber of the event it takes first, by reference.
    Subscriber,
}

impl Kind {
    /// The function, in error messages.
    fn noun(self) -> &'static str {
        match self {
            Kind::Handler => "handler",
            Kind::Subscriber => "subscriber",
        }
    }
}

pub(crate) fn expand(function: &ItemFn, kind: Kind) -> syn::Result<TokenStream> {
    let signature = &function.sig;
    let name = &signature.ident;
    let noun = kind.noun();
    if let Safety::Unsafe(token) = &signature.safety {
        let caller = match kind {
            Kind::Handler => "send",
            Kind::Subscriber => "publish",
        };
        return Err(syn::Error::new(
            token.span(),
            format!(
                "a {noun} can't be `unsafe`: `{caller}` calls it without an `unsafe` block. Make the function safe, and call the unsafe code from its body"
            ),
        ));
    }
    if kind == Kind::Subscriber
        && let Some(param) = signature
            .generics
            .params
            .iter()
            .find(|p| !matches!(p, GenericParam::Lifetime(_)))
    {
        return Err(syn::Error::new(
            param.span(),
            "a subscriber can only be generic over lifetimes: `publish` finds it from the type of its event, which must be known",
        ));
    }
    let mut arguments = signature.inputs.iter().map(|argument| match argument {
        FnArg::Typed(argument) => Ok(argument),
        FnArg::Receiver(receiver) => Err(syn::Error::new(
            receiver.span(),
            format!("`#[{noun}]` goes on a free function, which can't take `self`"),
        )),
    });
    let Some(message) = arguments.next() else {
        let message = match kind {
            Kind::Handler => {
                "a handler takes its message first: `fn handle(message: Message, dependency: &Dependency, ...)`"
            }
            Kind::Subscriber => {
                "a subscriber takes its event first, by reference: `fn on_event(event: &Event, dependency: &Dependency, ...)`"
            }
        };
        return Err(syn::Error::new(signature.paren_token.span.join(), message));
    };
    let message = message?;
    let dependencies = arguments.collect::<syn::Result<Vec<_>>>()?;
    let mut attrs = std::iter::once(message)
        .chain(dependencies.iter().copied())
        .flat_map(|a| &a.attrs);
    if let Some(attr) = attrs.find(|a| mentions_inject(&a.meta) && !is_inject(a)) {
        return Err(syn::Error::new(
            attr.span(),
            "a `#[cfg_attr]` giving `#[inject(..)]` can't give other attributes: the `inject` goes to the field of the dependency, and the argument keeps the others. Give them in a `#[cfg_attr]` of their own (ex: `#[cfg_attr(test, inject(..))] #[cfg_attr(test, allow(..))]`)",
        ));
    }
    if let Some(attr) = message.attrs.iter().find(|a| is_inject(a)) {
        let message = match kind {
            Kind::Handler => {
                "`send` gives the message to its handler: it isn't injected. `#[inject(..)]` goes on the dependencies after it"
            }
            Kind::Subscriber => {
                "`publish` gives the event to its subscribers: it isn't injected. `#[inject(..)]` goes on the dependencies after it"
            }
        };
        return Err(syn::Error::new(attr.span(), message));
    }

    // The message, or the event a subscriber borrows.
    let message_ty = match (kind, &*message.ty) {
        (Kind::Handler, ty) => ty,
        (Kind::Subscriber, Type::Reference(r)) if r.mutability.is_none() => &*r.elem,
        (Kind::Subscriber, ty) => {
            return Err(syn::Error::new(
                ty.span(),
                "a subscriber takes its event by shared reference, which every subscriber of the event gets: `event: &Event`",
            ));
        }
    };
    if kind == Kind::Subscriber
        && let Some(unsized_ty) = unsized_type(message_ty)
    {
        return Err(syn::Error::new(
            unsized_ty.span(),
            "a subscriber's event is a sized type, which `publish` borrows: not `str`, a slice, nor `dyn Trait`. Use a type of your own (ex: `struct Said(String)`, rather than `str`)",
        ));
    }
    let function_lifetimes = signature
        .generics
        .params
        .iter()
        .filter_map(|p| match p {
            GenericParam::Lifetime(l) => Some(l.lifetime.ident.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    ensure_nameable(message_ty, kind)?;
    ensure_found_by_message(&signature.generics, message_ty)?;
    for dependency in &dependencies {
        if let Some(span) = impl_trait(&dependency.ty) {
            return Err(syn::Error::new(
                span,
                format!(
                    "a {noun}'s dependency can't be `impl Trait`: the provider creates a value of a known type. Use that type, or a trait object (ex: `&dyn Trait`)"
                ),
            ));
        }
    }

    // The provider borrow: the lifetime of the struct, when it has dependencies. Without any, a
    // handler borrows nothing: its lifetimes can only be `'static`. A subscriber's struct always
    // has it, so that its module names it the same way (`subscriber<'static>`).
    let tokens = function.to_token_stream();
    let borrow = (kind == Kind::Subscriber || !dependencies.is_empty()).then(|| {
        Lifetime::new(
            &format!("'{}", fresh_ident(format_ident!("h"), &tokens)),
            Span::call_site(),
        )
    });
    let borrow_name = borrow
        .as_ref()
        .map_or_else(|| "static".to_owned(), |l| l.ident.to_string());
    let rename = |tokens: TokenStream| {
        function_lifetimes.iter().fold(tokens, |tokens, lifetime| {
            rename_lifetime(tokens, &lifetime.to_string(), &borrow_name)
        })
    };
    // A dependency, with its elided lifetimes named: written both ways (`&Config`, `&'a Config`), the
    // same request would be ambiguous.
    let at_borrow = |ty: &Type| {
        let ty = rename(elide_to_prov(ty).to_token_stream());
        rename_lifetime(ty, "prov", &borrow_name)
    };
    // The message, or the event, at any lifetimes: the function's lifetimes that it names are its
    // own, rather than the provider borrow.
    let borrowed = Borrowed::new(message_ty, &function_lifetimes, &tokens);
    let ties = Tie::all(&signature.generics, &message.ty, &dependencies, kind);
    if kind == Kind::Handler {
        ensure_ties_are_free(signature, &ties, &dependencies)?;
    }
    let params = Params::new(
        &signature.generics,
        &dependencies,
        &borrowed,
        &function_lifetimes,
        &borrow_name,
    );

    let fields = dependencies
        .iter()
        .enumerate()
        .map(|(i, dependency)| Field {
            name: field_name(dependency, i, &tokens),
            ty: at_borrow(&dependency.ty),
            // Its value, given by `#[inject(..)]`, names the function's lifetimes as its type does.
            injects: dependency
                .attrs
                .iter()
                .filter(|a| is_inject(a))
                .map(|a| rename(a.to_token_stream()))
                .collect(),
            // An argument that `#[cfg]` removes has neither a field nor a place in the call.
            cfgs: dependency
                .attrs
                .iter()
                .filter(|a| configures(&a.meta))
                .cloned()
                .collect(),
        })
        .collect::<Vec<_>>();
    // A lifetime of the function that only an `#[inject(..)]` names looks needless once the
    // attribute is gone: eliding it, as clippy would suggest, breaks the attribute.
    let injects_name_lifetimes = dependencies.iter().flat_map(|d| &d.attrs).any(|a| {
        is_inject(a) && rename(a.to_token_stream()).to_string() != a.to_token_stream().to_string()
    });
    // What the function returns, as the impls write it, and whether it uses `impl Trait`.
    // Its elided lifetimes are those of the message, if it borrows: Rust accepts them only when a
    // single argument does.
    let (returned, opaque) = match &signature.output {
        ReturnType::Default => (quote! { () }, false),
        ReturnType::Type(_, ty) => {
            let ty = syn::parse2::<Type>(rename(borrowed.rename(ty.to_token_stream())))?;
            let elided = borrowed.lifetimes.first().map(|(fresh, _)| fresh);
            (
                output_type(&ty, elided.or(borrow.as_ref())),
                impl_trait(&ty).is_some(),
            )
        }
    };
    // It is given through a param bound to it, so that a private type it names doesn't make the
    // public impls name it (see `nject::__private::Itself`). A type using `impl Trait` can't be
    // bound: it is written as is.
    let output_param = (!opaque).then(|| fresh_ident(format_ident!("NjectOutput"), &tokens));
    let output_bound = output_param.as_ref().map(|param| {
        quote! { #returned: ::nject::__private::Itself<Itself = #param>, }
    });
    let returned = match &output_param {
        Some(param) => param.to_token_stream(),
        None => returned,
    };
    // The call, giving its value as the param (see `nject::__private::Itself`).
    let given = |call: TokenStream| {
        // The future of a function tying its arguments names a lifetime that the impl doesn't have,
        // which its `Output` can't. A block awaiting it only holds the arguments, at their own.
        let call = match signature.asyncness.is_some() && !ties.is_empty() {
            true => quote! { async move { #call.await } },
            false => call,
        };
        match (&output_param, signature.asyncness) {
            (None, _) => call,
            (Some(_), None) => quote! { ::nject::__private::Itself::itself(#call) },
            (Some(_), Some(_)) => quote! { ::nject::__private::Returned::new(#call) },
        }
    };
    let output = match signature.asyncness {
        Some(token) => quote_spanned! {token.span()=>
            ::nject::__private::opaque!(::core::future::Future<Output = #returned>)
        },
        None => returned,
    };

    let attrs = shared_attrs(&function.attrs);
    let Params { declared, keys, .. } = &params;
    let struct_params = generics(
        borrow
            .iter()
            .map(ToTokens::to_token_stream)
            .chain(declared.iter().cloned()),
    );
    let struct_bounds = where_clause(&params.on_struct);
    let field_names = fields.iter().map(|f| &f.name).collect::<Vec<_>>();
    let field_types = fields.iter().map(|f| {
        let (ty, borrow) = (&f.ty, &borrow);
        quote! { ::nject::__private::AtBorrow<#borrow, fn(&()) -> #ty> }
    });
    let field_injects = fields.iter().map(|f| &f.injects);
    let field_cfgs = fields.iter().map(|f| &f.cfgs).collect::<Vec<_>>();
    // A subscriber without dependencies still borrows the provider (see `borrow`).
    // So does one whose fields `#[cfg]` can remove: the borrow would be unused.
    let cfg_fields = fields.iter().any(|f| !f.cfgs.is_empty());
    let phantom = ((kind == Kind::Subscriber && fields.is_empty()) || cfg_fields).then(|| {
        let phantom = fresh_ident(format_ident!("nject_borrow"), &tokens);
        quote! {
            #[inject(::core::marker::PhantomData)]
            #phantom: ::core::marker::PhantomData<&#borrow ()>,
        }
    });
    // The type params that no dependency uses are those of the message only.
    let types = &params.types;
    let phantom_types = (!types.is_empty()).then(|| {
        let phantom = fresh_ident(format_ident!("nject_types"), &tokens);
        quote! {
            #[inject(::core::marker::PhantomData)]
            #phantom: ::core::marker::PhantomData<fn() -> (#(::core::marker::PhantomData<#types>,)*)>,
        }
    });
    let struct_body = quote! {
        { #(#(#field_cfgs)* #(#field_injects)* #field_names: #field_types,)* #phantom #phantom_types }
    };
    let handler_lifetime = Lifetime::new("'prov", Span::call_site());
    let struct_at = |borrow: Option<&Lifetime>| {
        let args = generics(
            borrow
                .into_iter()
                .map(ToTokens::to_token_stream)
                .chain(keys.iter().map(ToTokens::to_token_stream)),
        );
        quote! { #name #args }
    };
    let handler_ty = struct_at(borrow.as_ref().map(|_| &handler_lifetime));
    let struct_ty = struct_at(borrow.as_ref());

    // The struct is public, though hidden, whatever the function's visibility: the `Message` impl
    // of a public message names a handler's, and the type of a publish names a subscriber's, which
    // Rust rejects where a private one isn't visible (ex: publishing in another crate).
    // The struct takes the span of the function's name, which errors about creating it point to.
    // Its bounds can name private traits, as the function's do.
    let private_bounds = struct_bounds
        .is_some()
        .then(|| quote!(#[allow(private_bounds)]));
    let item = quote_spanned! {name.span()=>
        #(#attrs)*
        #[doc(hidden)]
        #[allow(non_camel_case_types)]
        #private_bounds
        #[::nject::injectable]
        pub struct #name #struct_params #struct_bounds #struct_body
    };
    let lifetimes = borrowed.lifetimes.iter().map(|(fresh, _)| fresh);
    // The param of `handle` giving the message or the event, unless it would shadow the function
    // it calls (ex: a subscriber named `event`).
    let param = |param: &str| fresh_ident(format_ident!("{param}"), &name.to_token_stream());
    let (message_arg, event_arg) = (param("message"), param("event"));
    let handler_call =
        given(quote! { #name(#message_arg, #(#(#field_cfgs)* self.#field_names),*) });
    let subscriber_call =
        given(quote! { #name(#event_arg, #(#(#field_cfgs)* self.#field_names),*) });
    let impls = match kind {
        Kind::Handler => {
            let message_ty = &borrowed.ty;
            let message_params = generics(
                lifetimes
                    .clone()
                    .map(ToTokens::to_token_stream)
                    .chain(declared.iter().cloned()),
            );
            let through_handler = params.on_handler_only.then(|| {
                quote! { for<#borrow> #struct_ty: ::nject::Handler<#message_ty> }
            });
            let message_bounds = params.on_message.iter().cloned().chain(through_handler);
            let message_bounds = where_clause(&message_bounds.collect::<Vec<_>>());
            // A second handler of the same message is a conflicting `Message` impl: reported on
            // the type of its message.
            let message_impl = quote_spanned! {message_ty.span()=>
                impl #message_params ::nject::Message for #message_ty #message_bounds
            };
            let handler_params = generics(
                borrow
                    .iter()
                    .chain(lifetimes)
                    .map(ToTokens::to_token_stream)
                    .chain(declared.iter().cloned())
                    .chain(output_param.iter().map(ToTokens::to_token_stream)),
            );
            let handler_bounds = &params.on_handler;
            quote! {
                #(#attrs)*
                #message_impl {
                    type Handler<#handler_lifetime> = #handler_ty;
                }

                #(#attrs)*
                impl #handler_params ::nject::Handler<#message_ty> for #struct_ty
                    where #(#handler_bounds,)* #output_bound
                {
                    type Output = #output;

                    #[inline]
                    fn handle(self, #message_arg: #message_ty) -> Self::Output {
                        #handler_call
                    }
                }
            }
        }
        Kind::Subscriber => {
            let event_borrow = Lifetime::new(
                &format!("'{}", fresh_ident(format_ident!("e"), &tokens)),
                Span::call_site(),
            );
            let is_async = signature.asyncness.is_some();
            // The event can borrow: the struct handles it at any lifetimes, and the subscription
            // names it at `'static`, since publishing compares events without their lifetimes.
            let (event_ty, static_event) = (&borrowed.ty, &borrowed.at_static);
            // The event through a param bound to it, so that a private event doesn't make the
            // public struct's impl name it (see `nject::__private::Itself`).
            let event_param = fresh_ident(format_ident!("NjectEvent"), &tokens);
            quote! {
                #(#attrs)*
                impl<#borrow, #event_borrow, #(#lifetimes,)* #output_param> ::nject::Handler<&#event_borrow #event_ty> for #struct_ty
                    where #output_bound
                {
                    type Output = #output;

                    #[inline]
                    fn handle(self, #event_arg: &#event_borrow #event_ty) -> Self::Output {
                        #subscriber_call
                    }
                }

                #(#attrs)*
                impl<#event_param> ::nject::__private::Subscription for #name<'static>
                    where #static_event: ::nject::__private::Itself<Itself = #event_param>
                {
                    type Event = #event_param;
                    type Handler<#handler_lifetime> = #handler_ty;
                    const ASYNC: bool = #is_async;
                }
            }
        }
    };
    let mut function = without_injects(function);
    if injects_name_lifetimes {
        function
            .attrs
            .push(syn::parse_quote!(#[allow(clippy::needless_lifetimes)]));
    }
    Ok(quote! {
        #function

        #item

        #impls
    })
}

/// A dependency of the handler: a field of its struct.
struct Field {
    name: Ident,
    ty: TokenStream,
    /// Its `#[inject(..)]` attributes, if the provider creates it with them.
    injects: Vec<TokenStream>,
    /// The `#[cfg]` of its argument, which the field and the call take too.
    cfgs: Vec<Attribute>,
}

/// The field holding a dependency: named like its argument, or by its position if the argument
/// is a pattern (ex: `_`).
fn field_name(argument: &PatType, index: usize, tokens: &TokenStream) -> Ident {
    match &*argument.pat {
        Pat::Ident(p) if p.subpat.is_none() => p.ident.clone(),
        _ => fresh_ident(format_ident!("nject_{index}"), tokens),
    }
}

/// Generic params, or args, unless there are none.
fn generics(params: impl Iterator<Item = TokenStream>) -> Option<TokenStream> {
    let params = params.collect::<Vec<_>>();
    (!params.is_empty()).then(|| quote! { <#(#params),*> })
}

/// A `where` clause, unless there is no predicate.
fn where_clause(predicates: &[TokenStream]) -> Option<TokenStream> {
    (!predicates.is_empty()).then(|| quote! { where #(#predicates),* })
}

/// The type, if it is unsized as written: `str`, a slice, or `dyn Trait`, in parentheses or not.
/// Rust reports the others (ex: an alias of `str`), on the impls.
fn unsized_type(ty: &Type) -> Option<&Type> {
    match ty {
        Type::Paren(paren) => unsized_type(&paren.elem),
        Type::Group(group) => unsized_type(&group.elem),
        Type::Slice(_) | Type::TraitObject(_) => Some(ty),
        Type::Path(path) if path.qself.is_none() && path.path.is_ident("str") => Some(ty),
        _ => None,
    }
}

/// Neither a message nor an event can be `impl Trait`.
fn ensure_nameable(ty: &Type, kind: Kind) -> syn::Result<()> {
    let Some(span) = impl_trait(ty) else {
        return Ok(());
    };
    let message = match kind {
        Kind::Handler => {
            "a handler's message can't be `impl Trait`: `send` finds the handler from the type of the message. Name the type it holds with a generic parameter (ex: `fn save<T: Entity>(message: Save<T>)`)"
        }
        Kind::Subscriber => {
            "a subscriber's event can't be `impl Trait`: `publish` finds the subscribers from the type of the event, which must be known"
        }
    };
    Err(syn::Error::new(span, message))
}
