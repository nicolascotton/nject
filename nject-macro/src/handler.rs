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
//! `#[inject(..)]` on a dependency goes to its field, which the provider then creates with it, as
//! on the field of any `#[injectable]` struct, and so does a `#[cfg_attr]` applying only it: the
//! function keeps its other attributes.

use crate::core::{fresh_ident, rename_lifetime};
use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::visit_mut::{self, VisitMut};
use syn::{
    Attribute, FnArg, GenericParam, Ident, ItemFn, Lifetime, Meta, Pat, PatType, ReturnType,
    Safety, Token, Type, TypeParamBound,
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
    if let Some(param) = signature
        .generics
        .params
        .iter()
        .find(|p| !matches!(p, GenericParam::Lifetime(_)))
    {
        let message = match kind {
            Kind::Handler => {
                "a handler can only be generic over lifetimes: `send` finds it from the type of its message, which must be known. To handle a generic message, implement `nject::Message` and `nject::Handler` by hand"
            }
            Kind::Subscriber => {
                "a subscriber can only be generic over lifetimes: `publish` finds it from the type of its event, which must be known"
            }
        };
        return Err(syn::Error::new(param.span(), message));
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
    ensure_owned_message(message_ty, &function_lifetimes, kind)?;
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
    let renamed = |ty: &Type| rename(ty.to_token_stream());

    let fields = dependencies
        .iter()
        .enumerate()
        .map(|(i, dependency)| Field {
            name: field_name(dependency, i, &tokens),
            ty: renamed(&dependency.ty),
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
    let (returned, opaque) = match &signature.output {
        ReturnType::Default => (quote! { () }, false),
        ReturnType::Type(_, ty) => {
            let ty = syn::parse2::<Type>(renamed(ty))?;
            (output_type(&ty, borrow.as_ref()), impl_trait(&ty).is_some())
        }
    };
    // It is given through a param bound to it, so that a private type it names doesn't make the
    // public impls name it (see `nject::__private::Itself`). A type using `impl Trait` can't be
    // bound: it is written as is.
    let output_param = (!opaque).then(|| fresh_ident(format_ident!("NjectOutput"), &tokens));
    let output_bound = output_param.as_ref().map(|param| {
        quote! { where #returned: ::nject::__private::Itself<Itself = #param> }
    });
    let returned = match &output_param {
        Some(param) => param.to_token_stream(),
        None => returned,
    };
    // The call, giving its value as the param (see `nject::__private::Itself`).
    let given = |call: TokenStream| match (&output_param, signature.asyncness) {
        (None, _) => call,
        (Some(_), None) => quote! { ::nject::__private::Itself::itself(#call) },
        (Some(_), Some(_)) => quote! { ::nject::__private::Returned::new(#call) },
    };
    let output = match signature.asyncness {
        Some(token) => quote_spanned! {token.span()=>
            ::nject::__private::opaque!(::core::future::Future<Output = #returned>)
        },
        None => returned,
    };

    let attrs = shared_attrs(&function.attrs);
    let struct_params = borrow.as_ref().map(|b| quote! { <#b> });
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
    let struct_body = quote! {
        { #(#(#field_cfgs)* #(#field_injects)* #field_names: #field_types,)* #phantom }
    };
    let handler_lifetime = Lifetime::new("'prov", Span::call_site());
    let handler_ty = match &borrow {
        Some(_) => quote! { #name<#handler_lifetime> },
        None => quote! { #name },
    };
    let struct_ty = match &borrow {
        Some(b) => quote! { #name<#b> },
        None => quote! { #name },
    };

    // The struct is public, though hidden, whatever the function's visibility: the `Message` impl
    // of a public message names a handler's, and the type of a publish names a subscriber's, which
    // Rust rejects where a private one isn't visible (ex: publishing in another crate).
    // The struct takes the span of the function's name, which errors about creating it point to.
    let item = quote_spanned! {name.span()=>
        #(#attrs)*
        #[doc(hidden)]
        #[allow(non_camel_case_types)]
        #[::nject::injectable]
        pub struct #name #struct_params #struct_body
    };
    let comma = (borrow.is_some() && output_param.is_some()).then(|| quote!(,));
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
            // A second handler of the same message is a conflicting `Message` impl: reported on
            // the type of its message.
            let message_impl = quote_spanned! {message_ty.span()=>
                impl ::nject::Message for #message_ty
            };
            quote! {
                #(#attrs)*
                #message_impl {
                    type Handler<#handler_lifetime> = #handler_ty;
                }

                #(#attrs)*
                impl<#borrow #comma #output_param> ::nject::Handler<#message_ty> for #struct_ty #output_bound {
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
            let (event_ty, event_lifetimes, static_event) =
                event_lifetimes(message_ty, &function_lifetimes, &tokens);
            // The event through a param bound to it, so that a private event doesn't make the
            // public struct's impl name it (see `nject::__private::Itself`).
            let event_param = fresh_ident(format_ident!("NjectEvent"), &tokens);
            quote! {
                #(#attrs)*
                impl<#borrow, #event_borrow, #(#event_lifetimes,)* #output_param> ::nject::Handler<&#event_borrow #event_ty> for #struct_ty #output_bound {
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
            // An associated type captures the lifetimes of its impl: there is nothing to choose.
            let bounds = t
                .bounds
                .iter()
                .filter(|b| !matches!(b, TypeParamBound::PreciseCapture(_)));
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

/// The event a subscriber borrows (`ty`), with the lifetimes it can have: its elided lifetimes, and
/// the function's lifetime params, which the caller chooses. Gives the event with a fresh lifetime
/// param for each (the same for each use of a function's lifetime), those params, and the event
/// with `'static` for each, which publishing compares with others: without their lifetimes.
/// Function pointers and `Fn(..)` arguments keep their own elision. Lifetimes hidden in paths
/// (ex: `Renamed` for `Renamed<'a>`) are reported by Rust, on the impls.
fn event_lifetimes(
    ty: &Type,
    function_lifetimes: &[Ident],
    tokens: &TokenStream,
) -> (Type, Vec<Lifetime>, Type) {
    struct Lifetimes<'a> {
        function_lifetimes: &'a [Ident],
        tokens: &'a TokenStream,
        /// The fresh params, and the function's lifetime each stands for, if any.
        fresh: Vec<(Lifetime, Option<Ident>)>,
        /// Replaces each lifetime with `'static`, rather than a fresh param.
        to_static: bool,
    }
    impl Lifetimes<'_> {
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
    }
    impl VisitMut for Lifetimes<'_> {
        fn visit_type_reference_mut(&mut self, r: &mut syn::TypeReference) {
            if r.lifetime.is_none() {
                r.lifetime = Some(self.replace(None, r.and_token.span()));
            }
            visit_mut::visit_type_reference_mut(self, r);
        }
        fn visit_lifetime_mut(&mut self, lifetime: &mut Lifetime) {
            if lifetime.ident == "_" {
                *lifetime = self.replace(None, lifetime.span());
            } else if self.function_lifetimes.contains(&lifetime.ident) {
                let of = lifetime.ident.clone();
                *lifetime = self.replace(Some(&of), lifetime.span());
            }
        }
        fn visit_type_fn_ptr_mut(&mut self, _: &mut syn::TypeFnPtr) {}
        fn visit_parenthesized_generic_arguments_mut(
            &mut self,
            _: &mut syn::ParenthesizedGenericArguments,
        ) {
        }
    }
    let mut lifetimes = Lifetimes {
        function_lifetimes,
        tokens,
        fresh: Vec::new(),
        to_static: false,
    };
    let mut event = ty.clone();
    lifetimes.visit_type_mut(&mut event);
    let mut static_event = ty.clone();
    Lifetimes {
        to_static: true,
        fresh: Vec::new(),
        ..lifetimes
    }
    .visit_type_mut(&mut static_event);
    let params = lifetimes.fresh.into_iter().map(|(l, _)| l).collect();
    (event, params, static_event)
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

/// A message can't borrow: its type can't use the function's lifetimes, nor elided ones (except in
/// function pointers and `Fn(..)` arguments, which elide their own). Lifetimes hidden in paths are
/// reported by Rust, on the `nject::Message` impl. Neither it nor an event can be `impl Trait`; an
/// event can borrow (see `event_lifetimes`).
fn ensure_owned_message(ty: &Type, function_lifetimes: &[Ident], kind: Kind) -> syn::Result<()> {
    if let Some(span) = impl_trait(ty) {
        let message = match kind {
            Kind::Handler => {
                "a handler's message can't be `impl Trait`: `send` finds the handler from the type of the message, which must be known"
            }
            Kind::Subscriber => {
                "a subscriber's event can't be `impl Trait`: `publish` finds the subscribers from the type of the event, which must be known"
            }
        };
        return Err(syn::Error::new(span, message));
    }
    if kind == Kind::Subscriber {
        return Ok(());
    }
    struct Borrows<'a> {
        function_lifetimes: &'a [Ident],
        in_fn: usize,
        found: Option<Span>,
    }
    impl<'ast> Visit<'ast> for Borrows<'_> {
        fn visit_type_reference(&mut self, r: &'ast syn::TypeReference) {
            if r.lifetime.is_none() && self.in_fn == 0 {
                self.found.get_or_insert(r.and_token.span());
            }
            visit::visit_type_reference(self, r);
        }
        fn visit_lifetime(&mut self, lifetime: &'ast Lifetime) {
            let elided = lifetime.ident == "_" && self.in_fn == 0;
            if elided || self.function_lifetimes.contains(&lifetime.ident) {
                self.found.get_or_insert(lifetime.span());
            }
        }
        fn visit_type_fn_ptr(&mut self, f: &'ast syn::TypeFnPtr) {
            self.in_fn += 1;
            visit::visit_type_fn_ptr(self, f);
            self.in_fn -= 1;
        }
        fn visit_parenthesized_generic_arguments(
            &mut self,
            a: &'ast syn::ParenthesizedGenericArguments,
        ) {
            self.in_fn += 1;
            visit::visit_parenthesized_generic_arguments(self, a);
            self.in_fn -= 1;
        }
    }
    let mut borrows = Borrows {
        function_lifetimes,
        in_fn: 0,
        found: None,
    };
    borrows.visit_type(ty);
    let message = "a handler's message can't borrow: `send` takes it by value. Use an owned type (ex: `String` rather than `&str`), or `'static`";
    match borrows.found {
        Some(span) => Err(syn::Error::new(span, message)),
        None => Ok(()),
    }
}
