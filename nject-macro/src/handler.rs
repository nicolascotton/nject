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

use crate::core::{elide_to_prov, fresh_ident, names_lifetime, rename_lifetime};
use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::visit_mut::{self, VisitMut};
use syn::{
    Attribute, CapturedParam, FnArg, GenericParam, Generics, Ident, ItemFn, Lifetime, Meta, Pat,
    PatType, PreciseCapture, PredicateType, ReturnType, Safety, Signature, Token, Type,
    TypeParamBound, WherePredicate,
};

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

/// Whether an attribute gives a dependency: `#[inject(..)]`, or a `#[cfg_attr]` applying only it,
/// which goes to the field as is, as on the field of an `#[injectable]` struct.
fn is_inject(attr: &Attribute) -> bool {
    injects(&attr.meta)
}

fn injects(meta: &Meta) -> bool {
    applies_inject(meta, true)
}

/// Whether an attribute gives `#[inject(..)]`, maybe among others (see `is_inject`).
fn mentions_inject(meta: &Meta) -> bool {
    applies_inject(meta, false)
}

/// Whether `meta` is `#[inject(..)]`, or a `#[cfg_attr]` applying it, at any depth: only it if
/// `only`, else maybe among others.
fn applies_inject(meta: &Meta, only: bool) -> bool {
    if meta.path().is_ident("inject") {
        return true;
    }
    let Meta::List(list) = meta else {
        return false;
    };
    if !list.path.is_ident("cfg_attr") {
        return false;
    }
    let Ok(metas) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated) else {
        return false;
    };
    let mut applied = metas.iter().skip(1).peekable();
    if applied.peek().is_none() {
        return false;
    }
    match only {
        true => applied.all(|m| applies_inject(m, true)),
        false => applied.any(|m| applies_inject(m, false)),
    }
}

/// The function, without the `#[inject(..)]` of its arguments, which go to the fields of its struct:
/// an argument can't have an attribute macro (see `is_inject`).
pub(crate) fn without_injects(function: &ItemFn) -> ItemFn {
    let mut function = function.clone();
    for argument in &mut function.sig.inputs {
        if let FnArg::Typed(argument) = argument {
            // With those giving it among others, which are an error: reported alone.
            argument.attrs.retain(|a| !mentions_inject(&a.meta));
        }
    }
    function
}

/// The field holding a dependency: named like its argument, or by its position if the argument
/// is a pattern (ex: `_`).
fn field_name(argument: &PatType, index: usize, tokens: &TokenStream) -> Ident {
    match &*argument.pat {
        Pat::Ident(p) if p.subpat.is_none() => p.ident.clone(),
        _ => fresh_ident(format_ident!("nject_{index}"), tokens),
    }
}

/// The attributes of the function that also apply to the items generated for it: `#[cfg]`, so that
/// they exist with the function, and the lints it allows, also with `#[cfg_attr]`. Other
/// attributes, such as `#[expect]` or `#[cfg_attr(.., instrument)]`, are the function's own.
fn shared_attrs(attrs: &[Attribute]) -> Vec<Attribute> {
    attrs.iter().filter(|a| shared(&a.meta)).cloned().collect()
}

/// Whether an attribute configures what it is on: `#[cfg]`, or a `#[cfg_attr]` applying only `#[cfg]`.
fn configures(meta: &Meta) -> bool {
    if meta.path().is_ident("cfg") {
        return true;
    }
    let Meta::List(list) = meta else {
        return false;
    };
    list.path.is_ident("cfg_attr")
        && list
            .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            .is_ok_and(|metas| metas.len() > 1 && metas.iter().skip(1).all(configures))
}

fn shared(meta: &Meta) -> bool {
    if meta.path().is_ident("cfg") || meta.path().is_ident("allow") {
        return true;
    }
    if !meta.path().is_ident("cfg_attr") {
        return false;
    }
    // `cfg_attr(predicate, attr, ...)`: shared if every attribute it applies is.
    let Meta::List(list) = meta else {
        return false;
    };
    list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        .is_ok_and(|metas| metas.len() > 1 && metas.iter().skip(1).all(shared))
}

/// The output type of the handler, from the return type of the function (`ty`, its lifetime params
/// renamed to the borrow): a function of the borrow (see `nject::__private::AtBorrow`), unless it
/// uses `impl Trait`, which can't be written there. Each `impl Trait` is then written with
/// `nject::__private::opaque`, and elided lifetimes are named after the borrow.
fn output_type(ty: &Type, borrow: Option<&Lifetime>) -> TokenStream {
    if impl_trait(ty).is_some() {
        let mut ty = ty.clone();
        Opaque {
            borrow: borrow
                .cloned()
                .unwrap_or_else(|| Lifetime::new("'static", Span::call_site())),
        }
        .visit_type_mut(&mut ty);
        return ty.into_token_stream();
    }
    match borrow {
        Some(borrow) => quote! { ::nject::__private::AtBorrow<#borrow, fn(&()) -> #ty> },
        None => ty.into_token_stream(),
    }
}

/// Writes each `impl Trait` of an output type with `nject::__private::opaque`, and names its elided
/// lifetimes after the borrow. Function pointers and `Fn(..)` arguments keep their own elision.
struct Opaque {
    borrow: Lifetime,
}

impl VisitMut for Opaque {
    fn visit_type_mut(&mut self, ty: &mut Type) {
        visit_mut::visit_type_mut(self, ty);
        if let Type::ImplTrait(t) = ty {
            let bounds = t.bounds.iter().map(|bound| match bound {
                TypeParamBound::PreciseCapture(capture) => captured(capture),
                bound => bound.to_token_stream(),
            });
            let tokens = quote_spanned! {t.impl_token.span=>
                ::nject::__private::opaque!(#(#bounds)+*)
            };
            *ty = Type::Verbatim(tokens);
        }
    }
    fn visit_type_reference_mut(&mut self, r: &mut syn::TypeReference) {
        if r.lifetime.is_none() {
            r.lifetime = Some(Lifetime::new(&self.borrow.to_string(), r.and_token.span()));
        }
        visit_mut::visit_type_reference_mut(self, r);
    }
    fn visit_lifetime_mut(&mut self, lifetime: &mut Lifetime) {
        if lifetime.ident == "_" {
            *lifetime = Lifetime::new(&self.borrow.to_string(), lifetime.span());
        }
    }
    fn visit_type_fn_ptr_mut(&mut self, _: &mut syn::TypeFnPtr) {}
    fn visit_parenthesized_generic_arguments_mut(
        &mut self,
        _: &mut syn::ParenthesizedGenericArguments,
    ) {
    }
}

/// `use<..>`, whose lifetimes are renamed to those of the impl: several can be the provider borrow,
/// or `'static` for a handler that borrows nothing, which `use` doesn't take.
fn captured(capture: &PreciseCapture) -> TokenStream {
    let mut lifetimes = Vec::new();
    let params = capture.params.iter().filter(|param| match param {
        CapturedParam::Lifetime(l) if l.ident == "static" || lifetimes.contains(&l) => false,
        CapturedParam::Lifetime(l) => {
            lifetimes.push(l);
            true
        }
        _ => true,
    });
    quote! { use<#(#params),*> }
}

/// The message of a handler, or the event a subscriber borrows, at any lifetimes: its elided
/// lifetimes, and the function's lifetime params, which the caller chooses. Function pointers and
/// `Fn(..)` arguments keep their own elision, though they can name the function's lifetimes.
/// Lifetimes hidden in paths (ex: `Renamed` for `Renamed<'a>`) are reported by Rust, on the impls.
struct Borrowed {
    /// The type, with a fresh lifetime param for each lifetime (the same for each use of a
    /// function's lifetime).
    ty: Type,
    /// Those params, and the function's lifetime each stands for, if any.
    lifetimes: Vec<(Lifetime, Option<Ident>)>,
    /// The type with `'static` for each, which publishing compares with others: without their
    /// lifetimes.
    at_static: Type,
}

impl Borrowed {
    fn new(ty: &Type, function_lifetimes: &[Ident], tokens: &TokenStream) -> Self {
        let mut fresh = FreshLifetimes {
            function_lifetimes,
            tokens,
            fresh: Vec::new(),
            to_static: false,
            in_fn: false,
        };
        let mut at_any = ty.clone();
        fresh.visit_type_mut(&mut at_any);
        let mut at_static = ty.clone();
        FreshLifetimes {
            to_static: true,
            fresh: Vec::new(),
            ..fresh
        }
        .visit_type_mut(&mut at_static);
        Self {
            ty: at_any,
            lifetimes: fresh.fresh,
            at_static,
        }
    }

    /// Whether the message names the function's lifetime `name`.
    fn names(&self, name: &Ident) -> bool {
        self.lifetimes
            .iter()
            .any(|(_, of)| of.as_ref() == Some(name))
    }

    /// Renames the function's lifetimes that the message names to its own.
    fn rename(&self, tokens: TokenStream) -> TokenStream {
        self.lifetimes.iter().fold(tokens, |tokens, (fresh, of)| {
            let Some(of) = of else { return tokens };
            rename_lifetime(tokens, &of.to_string(), &fresh.ident.to_string())
        })
    }
}

/// Replaces the lifetimes of a type (see `Borrowed`).
struct FreshLifetimes<'a> {
    function_lifetimes: &'a [Ident],
    tokens: &'a TokenStream,
    fresh: Vec<(Lifetime, Option<Ident>)>,
    /// Replaces each lifetime with `'static`, rather than a fresh param.
    to_static: bool,
    /// In a function pointer or `Fn(..)` arguments, which elide their own lifetimes.
    in_fn: bool,
}

impl FreshLifetimes<'_> {
    fn replace(&mut self, of: Option<&Ident>, span: Span) -> Lifetime {
        if self.to_static {
            return Lifetime::new("'static", span);
        }
        if let Some(of) = of
            && let Some((fresh, _)) = self.fresh.iter().find(|(_, f)| f.as_ref() == Some(of))
        {
            return fresh.clone();
        }
        let name = fresh_ident(format_ident!("ev{}", self.fresh.len()), self.tokens);
        let fresh = Lifetime::new(&format!("'{name}"), Span::call_site());
        self.fresh.push((fresh.clone(), of.cloned()));
        Lifetime {
            apostrophe: span,
            ..fresh
        }
    }

    fn visit_in_fn(&mut self, visit: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.in_fn, true);
        visit(self);
        self.in_fn = outer;
    }
}

impl VisitMut for FreshLifetimes<'_> {
    fn visit_type_reference_mut(&mut self, r: &mut syn::TypeReference) {
        if r.lifetime.is_none() && !self.in_fn {
            r.lifetime = Some(self.replace(None, r.and_token.span()));
        }
        visit_mut::visit_type_reference_mut(self, r);
    }
    fn visit_lifetime_mut(&mut self, lifetime: &mut Lifetime) {
        if lifetime.ident == "_" {
            if !self.in_fn {
                *lifetime = self.replace(None, lifetime.span());
            }
        } else if self.function_lifetimes.contains(&lifetime.ident) {
            let of = lifetime.ident.clone();
            *lifetime = self.replace(Some(&of), lifetime.span());
        }
    }
    fn visit_type_fn_ptr_mut(&mut self, f: &mut syn::TypeFnPtr) {
        self.visit_in_fn(|v| visit_mut::visit_type_fn_ptr_mut(v, f));
    }
    fn visit_parenthesized_generic_arguments_mut(
        &mut self,
        args: &mut syn::ParenthesizedGenericArguments,
    ) {
        self.visit_in_fn(|v| visit_mut::visit_parenthesized_generic_arguments_mut(v, args));
    }
}

/// The type and const params of a handler, which its struct and its impls take, with their bounds
/// as `where` predicates.
///
/// The `Message` impl can't name the provider borrow: a message has a handler for any borrow, so a
/// bound naming it is required for every one there (`for<'h> T: Load<'h>`). The struct doesn't take
/// the lifetimes of the message, nor the bounds naming them.
///
/// With such a bound, Rust can't tell what `T::Out` is in the `Message` impl (E0212): only the
/// `Handler` impl, which names the borrow, takes the bounds using it (see `on_handler_only`).
struct Params {
    /// Their declarations, without the bounds but `?Sized`.
    declared: Vec<TokenStream>,
    keys: Vec<Ident>,
    /// The type params only.
    types: Vec<Ident>,
    on_struct: Vec<TokenStream>,
    on_message: Vec<TokenStream>,
    on_handler: Vec<TokenStream>,
    /// Whether `on_handler` has bounds that the others can't: the `Message` impl then requires the
    /// struct to be the handler, for any borrow.
    on_handler_only: bool,
}

impl Params {
    fn new(
        generics: &Generics,
        dependencies: &[&PatType],
        borrowed: &Borrowed,
        function_lifetimes: &[Ident],
        borrow_name: &str,
    ) -> Self {
        let mut params = Self {
            declared: Vec::new(),
            keys: Vec::new(),
            types: Vec::new(),
            on_struct: Vec::new(),
            on_message: Vec::new(),
            on_handler: Vec::new(),
            on_handler_only: false,
        };
        // One predicate for each bound, so that each goes where the lifetimes it names are.
        let mut predicates = Vec::<WherePredicate>::new();
        for param in &generics.params {
            match param {
                GenericParam::Type(t) => {
                    let ident = &t.ident;
                    let (maybe, bounds): (Vec<_>, Vec<_>) = t
                        .bounds
                        .iter()
                        .partition(|b| matches!(b, TypeParamBound::Trait(b) if b.maybe.is_some()));
                    let maybe = (!maybe.is_empty()).then(|| quote!(: #(#maybe)+*));
                    params.declared.push(quote! { #ident #maybe });
                    params.keys.push(ident.clone());
                    params.types.push(ident.clone());
                    predicates.extend(bounds.iter().map(|b| syn::parse_quote!(#ident: #b)));
                    // A dependency borrows the provider, for any borrow: so do the types it uses.
                    if dependencies
                        .iter()
                        .any(|d| names_ident(d.to_token_stream(), ident))
                    {
                        predicates.push(syn::parse_quote!(#ident: 'static));
                    }
                }
                GenericParam::Const(c) => {
                    let (ident, ty) = (&c.ident, &c.ty);
                    params.declared.push(quote! { const #ident: #ty });
                    params.keys.push(ident.clone());
                }
                GenericParam::Lifetime(l) if !l.bounds.is_empty() => {
                    let (lifetime, bounds) = (&l.lifetime, &l.bounds);
                    predicates.push(syn::parse_quote!(#lifetime: #bounds));
                }
                GenericParam::Lifetime(_) => {}
            }
        }
        for predicate in generics.where_clause.iter().flat_map(|w| &w.predicates) {
            match predicate {
                WherePredicate::Type(p) => predicates.extend(p.bounds.iter().map(|bound| {
                    WherePredicate::Type(PredicateType {
                        bounds: std::iter::once(bound.clone()).collect(),
                        ..p.clone()
                    })
                })),
                predicate => predicates.push(predicate.clone()),
            }
        }

        let of_message = |l: &Ident| borrowed.names(l);
        // The function's lifetimes that the message doesn't name are the provider borrow.
        let of_provider = |l: &Ident| function_lifetimes.contains(l) && !of_message(l);
        let names_provider = |tokens: TokenStream| {
            let mut lifetimes = function_lifetimes.iter().filter(|l| of_provider(l));
            borrow_name != "static"
                && lifetimes.any(|l| names_lifetime(tokens.clone(), &l.to_string()))
        };
        // The types whose associated types only the `Handler` impl can name: those with a trait
        // naming the borrow. If a type has other traits, `T::Out` can be from any of them. The
        // struct then keeps its bounds when a dependency uses the type, as its fields can need them.
        let handler_only = params
            .types
            .iter()
            .filter(|ty| {
                let bounds = predicates.iter().filter_map(|p| match p {
                    WherePredicate::Type(p) => Some(p),
                    _ => None,
                });
                let traits = bounds
                    .filter(|p| matches!(&p.bounded_ty, Type::Path(t) if t.path.is_ident(*ty)))
                    .flat_map(|p| &p.bounds)
                    .filter(|b| matches!(b, TypeParamBound::Trait(_)))
                    .map(|b| names_provider(b.to_token_stream()))
                    .collect::<Vec<_>>();
                let mut dependencies = dependencies.iter();
                traits.contains(&true)
                    && (!traits.contains(&false)
                        || !dependencies.any(|d| names_ident(d.ty.to_token_stream(), ty)))
            })
            .cloned()
            .collect::<Vec<_>>();
        for predicate in predicates {
            let mut predicate = match predicate {
                WherePredicate::Lifetime(mut p) => {
                    // Between the lifetimes of the message. The others are the same borrow, which
                    // nothing ties to the message.
                    p.bounds = p
                        .bounds
                        .into_iter()
                        .filter(|b| of_message(&b.ident) || b.ident == "static")
                        .collect();
                    if of_message(&p.lifetime.ident) && !p.bounds.is_empty() {
                        let p = borrowed.rename(p.to_token_stream());
                        params.on_message.push(p.clone());
                        params.on_handler.push(p);
                    }
                    continue;
                }
                WherePredicate::Type(p) => p,
                _ => continue,
            };
            // Rust checks the others (ex: `Config: Clone`) where the handler calls the function.
            let tokens = predicate.to_token_stream();
            if !params.keys.iter().any(|k| names_ident(tokens.clone(), k)) {
                continue;
            }
            // Outliving every borrow of the provider.
            for bound in &mut predicate.bounds {
                if let TypeParamBound::Lifetime(l) = bound
                    && of_provider(&l.ident)
                {
                    *l = Lifetime::new("'static", l.span());
                }
            }
            let tokens = predicate.to_token_stream();
            let names = |of: &dyn Fn(&Ident) -> bool| {
                function_lifetimes
                    .iter()
                    .any(|l| of(l) && names_lifetime(tokens.clone(), &l.to_string()))
            };
            let (of_message, of_provider) = (names(&of_message), names(&of_provider));
            let renamed = |predicate: &PredicateType| {
                let tokens = borrowed.rename(predicate.to_token_stream());
                function_lifetimes.iter().fold(tokens, |tokens, l| {
                    rename_lifetime(tokens, &l.to_string(), borrow_name)
                })
            };
            let tokens = renamed(&predicate);
            if names_associated_type(&predicate, &handler_only) {
                params.on_handler.push(tokens);
                params.on_handler_only = true;
                continue;
            }
            if !of_message {
                params.on_struct.push(tokens.clone());
            }
            params.on_handler.push(tokens.clone());
            if !of_provider || borrow_name == "static" {
                params.on_message.push(tokens);
                continue;
            }
            // For any borrow, along with the lifetimes that the bound is for: Rust rejects a `for`
            // in another.
            let borrow = Lifetime::new(&format!("'{borrow_name}"), Span::call_site());
            let lifetimes = &mut predicate.lifetimes.get_or_insert_default().lifetimes;
            lifetimes.push(syn::parse_quote!(#borrow));
            for bound in &mut predicate.bounds {
                if let TypeParamBound::Trait(bound) = bound
                    && let Some(of_bound) = bound.lifetimes.take()
                {
                    lifetimes.extend(of_bound.lifetimes);
                }
            }
            params.on_message.push(renamed(&predicate));
        }
        params
    }
}

/// Whether a bound names an associated type of one of `types` without its trait (ex: `T::Out`,
/// rather than `<T as Load<'a>>::Out`).
fn names_associated_type(predicate: &PredicateType, types: &[Ident]) -> bool {
    struct Find<'a> {
        types: &'a [Ident],
        found: bool,
    }
    impl<'ast> Visit<'ast> for Find<'_> {
        fn visit_type_path(&mut self, ty: &'ast syn::TypePath) {
            let segments = &ty.path.segments;
            self.found |=
                ty.qself.is_none() && segments.len() > 1 && self.types.contains(&segments[0].ident);
            visit::visit_type_path(self, ty);
        }
    }
    let mut find = Find {
        types,
        found: false,
    };
    find.visit_predicate_type(predicate);
    find.found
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

/// Whether tokens name `ident`, including in groups, other than as a lifetime.
fn names_ident(tokens: TokenStream, ident: &Ident) -> bool {
    let mut after_apostrophe = false;
    tokens.into_iter().any(|token| {
        let names = match &token {
            TokenTree::Ident(i) => !after_apostrophe && i == ident,
            TokenTree::Group(g) => names_ident(g.stream(), ident),
            _ => false,
        };
        after_apostrophe = matches!(&token, TokenTree::Punct(p) if p.as_char() == '\'');
        names
    })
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

/// The span of the first `impl Trait` in a type.
fn impl_trait(ty: &Type) -> Option<Span> {
    struct Find(Option<Span>);
    impl<'ast> Visit<'ast> for Find {
        fn visit_type_impl_trait(&mut self, t: &'ast syn::TypeImplTrait) {
            self.0.get_or_insert(t.impl_token.span());
        }
    }
    let mut find = Find(None);
    find.visit_type(ty);
    find.0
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

/// The type of the message tells what the generic params of its handler are: it isn't one itself, nor
/// a reference to one, and it names each of them, unless a bound gives it (see `GivenParams`).
fn ensure_found_by_message(generics: &Generics, message_ty: &Type) -> syn::Result<()> {
    let mut found = FoundParams::default();
    found.visit_type(message_ty);
    let mut given = GivenParams::default();
    given.visit_generics(generics);
    for param in &generics.params {
        let (ident, example) = match param {
            GenericParam::Type(t) => {
                let ident = &t.ident;
                (ident, format!("struct Save<{ident}>(PhantomData<{ident}>)"))
            }
            GenericParam::Const(c) => {
                let (ident, ty) = (&c.ident, c.ty.to_token_stream());
                (ident, format!("struct Page<const {ident}: {ty}>"))
            }
            GenericParam::Lifetime(_) => continue,
        };
        if matches!(referent(message_ty), Type::Path(p) if p.path.is_ident(ident)) {
            return Err(syn::Error::new(
                message_ty.span(),
                format!(
                    "a handler's message can't be any type: `send` finds the handler from it. Take a type of your own holding it (ex: `struct Save<{ident}>({ident})`)"
                ),
            ));
        }
        if found.named.contains(ident) || given.0.named.contains(ident) {
            continue;
        }
        let message = match found.projected.contains(ident) {
            true => format!(
                "the type of the message only names an associated type of `{ident}`, which other types can share: `send` finds a handler, and its generic parameters, from its message. Add `{ident}` itself (ex: `{example}`)"
            ),
            false => format!(
                "`{ident}` isn't in the type of the message: `send` finds a handler, and its generic parameters, from its message. Add it there (ex: `{example}`)"
            ),
        };
        return Err(syn::Error::new(ident.span(), message));
    }
    Ok(())
}

/// The type that references point to, or the type itself.
fn referent(ty: &Type) -> &Type {
    match ty {
        Type::Reference(reference) => referent(&reference.elem),
        Type::Paren(paren) => referent(&paren.elem),
        Type::Group(group) => referent(&group.elem),
        ty => ty,
    }
}

/// The params that a bound gives, as an associated type of another: `T` in `I: Iterator<Item = T>`, or
/// `R` in `F: Fn() -> R`. Rust checks that the message names the other.
#[derive(Default)]
struct GivenParams(FoundParams);

impl<'ast> Visit<'ast> for GivenParams {
    fn visit_assoc_type(&mut self, assoc: &'ast syn::AssocType) {
        self.0.visit_type(&assoc.ty);
    }
    fn visit_parenthesized_generic_arguments(
        &mut self,
        args: &'ast syn::ParenthesizedGenericArguments,
    ) {
        self.0.visit_return_type(&args.output);
    }
}

/// The params that knowing a type gives: `T` in `Save<T>`, though not in `Save<T::Id>`,
/// `Save<<T as Entity>::Id>` nor `Save<module::T>`.
#[derive(Default)]
struct FoundParams {
    named: Vec<Ident>,
    /// Those only used to name an associated type.
    projected: Vec<Ident>,
}

impl<'ast> Visit<'ast> for FoundParams {
    fn visit_type_path(&mut self, ty: &'ast syn::TypePath) {
        if let Some(ident) = ty.path.get_ident() {
            self.named.push(ident.clone());
        } else if ty.qself.is_some() {
            // Nothing in a projection is found from it, neither its type nor the args of its trait.
            let mut within = Self::default();
            visit::visit_type_path(&mut within, ty);
            self.projected.extend(within.named);
            self.projected.extend(within.projected);
        } else {
            if ty.path.segments.len() > 1 {
                self.projected.push(ty.path.segments[0].ident.clone());
            }
            visit::visit_type_path(self, ty);
        }
    }
    /// A constant (ex: `[u8; N]`, `Page<{ N }>`).
    fn visit_expr_path(&mut self, expr: &'ast syn::ExprPath) {
        self.named.extend(expr.path.get_ident().cloned());
    }
    /// Its type is only known once expanded: any name in its tokens can be a param.
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        fn names(tokens: TokenStream, named: &mut Vec<Ident>) {
            for token in tokens {
                match token {
                    TokenTree::Ident(ident) => named.push(ident),
                    TokenTree::Group(group) => names(group.stream(), named),
                    _ => {}
                }
            }
        }
        names(mac.tokens.clone(), &mut self.named);
    }
}

/// Two arguments that the function takes at related lifetimes: the same one, or `'longer: 'shorter`.
/// The impls take them at lifetimes of their own, which nothing relates: `send` takes any message,
/// from any borrow of the provider. The call then gives both at a lifetime shorter than theirs,
/// which the impls can't name.
struct Tie {
    longer: Ident,
    shorter: Ident,
}

/// What gives a lifetime to an argument of the function, in the impls.
#[derive(PartialEq, Eq)]
enum Source<'a> {
    /// The message, or the event: each of its lifetimes is a param.
    Message(&'a Ident),
    /// The borrow of the event by `publish`.
    Event,
    /// The provider borrow, for every dependency.
    Provider,
}

impl Tie {
    /// The ties between the arguments: the message `message_ty` (for a subscriber, the reference to
    /// its event), and the dependencies.
    fn all(
        generics: &Generics,
        message_ty: &Type,
        dependencies: &[&PatType],
        kind: Kind,
    ) -> Vec<Self> {
        let names = |ty: &Type, l: &Ident| names_lifetime(ty.to_token_stream(), &l.to_string());
        let (event, message_ty) = match message_ty {
            Type::Reference(r) if kind == Kind::Subscriber => (r.lifetime.as_ref(), &*r.elem),
            ty => (None, ty),
        };
        let sources = |l| {
            let message = names(message_ty, l).then_some(Source::Message(l));
            let event = event.is_some_and(|e| e.ident == *l);
            let provider = dependencies.iter().any(|d| names(&d.ty, l));
            message
                .into_iter()
                .chain(event.then_some(Source::Event))
                .chain(provider.then_some(Source::Provider))
                .collect::<Vec<_>>()
        };
        // The `Handler` impl of a message has the bounds between its lifetimes.
        let tied = |a: &Source, b: &Source| match (a, b) {
            (Source::Message(_), Source::Message(_)) if kind == Kind::Handler => false,
            (a, b) => a != b,
        };
        let mut ties = Vec::new();
        for longer in generics.lifetimes().map(|l| &l.lifetime.ident) {
            for shorter in outlived(generics, longer) {
                let (of_longer, of_shorter) = (sources(longer), sources(shorter));
                if of_longer
                    .iter()
                    .any(|a| of_shorter.iter().any(|b| tied(a, b)))
                {
                    ties.push(Self {
                        longer: longer.clone(),
                        shorter: shorter.clone(),
                    });
                }
            }
        }
        ties
    }
}

/// The lifetimes that `lifetime` outlives, by the bounds of the function: itself first.
fn outlived<'a>(generics: &'a Generics, lifetime: &'a Ident) -> Vec<&'a Ident> {
    let declared = generics.lifetimes().map(|l| (&l.lifetime, &l.bounds));
    let predicates = generics.where_clause.iter().flat_map(|w| &w.predicates);
    let bounds = declared
        .chain(predicates.filter_map(|p| match p {
            WherePredicate::Lifetime(p) => Some((&p.lifetime, &p.bounds)),
            _ => None,
        }))
        .collect::<Vec<_>>();
    let mut outlived = vec![lifetime];
    let mut next = 0;
    while let Some(&longer) = outlived.get(next) {
        for (_, shorter) in bounds.iter().filter(|(l, _)| l.ident == *longer) {
            for l in *shorter {
                if !outlived.contains(&&l.ident) {
                    outlived.push(&l.ident);
                }
            }
        }
        next += 1;
    }
    outlived
}

/// The shorter lifetime of a tie is neither that of the message nor the provider borrow (see
/// `Tie`): the output of a handler can't name it, nor a trait bound of its types, which is for one of
/// them.
fn ensure_ties_are_free(
    signature: &Signature,
    ties: &[Tie],
    dependencies: &[&PatType],
) -> syn::Result<()> {
    for Tie { longer, shorter } in ties {
        let named = |tokens, l: &Ident| names_lifetime(tokens, &l.to_string());
        let it = match longer == shorter {
            true => "it".to_owned(),
            false => format!("`'{shorter}`"),
        };
        let reason = if named(signature.output.to_token_stream(), shorter) {
            format!("the output names {it}: it borrows one or the other")
        } else if trait_bound_names(&signature.generics, shorter) {
            format!("a trait bound names {it}: it is for one or the other")
        } else {
            continue;
        };
        let (tie, fix) = match longer == shorter {
            true => (
                format!("`'{longer}` is the lifetime of both the message and this dependency"),
                "Give the dependency a lifetime of its own, or elide it",
            ),
            false => (
                format!("`'{longer}: '{shorter}` ties this dependency to the message"),
                "Remove that bound",
            ),
        };
        let dependency = dependencies.iter().find(|d| {
            let ty = d.ty.to_token_stream();
            named(ty.clone(), longer) || named(ty, shorter)
        });
        let span = dependency.map_or_else(|| shorter.span(), |d| d.ty.span());
        return Err(syn::Error::new(span, format!("{tie}, and {reason}. {fix}")));
    }
    Ok(())
}

/// Whether a trait bound on the types of the function names a lifetime (ex: `T: Load<'a>`).
fn trait_bound_names(generics: &Generics, lifetime: &Ident) -> bool {
    let names = |tokens| names_lifetime(tokens, &lifetime.to_string());
    let in_trait = |bound: &TypeParamBound| {
        matches!(bound, TypeParamBound::Trait(_)) && names(bound.to_token_stream())
    };
    let on_types = |p: &PredicateType| {
        let tokens = p.to_token_stream();
        let mut types = generics.type_params();
        types.any(|t| names_ident(tokens.clone(), &t.ident))
    };
    let mut predicates = generics.where_clause.iter().flat_map(|w| &w.predicates);
    generics
        .type_params()
        .any(|t| t.bounds.iter().any(in_trait))
        || predicates.any(|p| match p {
            WherePredicate::Type(p) => {
                on_types(p)
                    && (names(p.bounded_ty.to_token_stream()) || p.bounds.iter().any(in_trait))
            }
            _ => false,
        })
}
