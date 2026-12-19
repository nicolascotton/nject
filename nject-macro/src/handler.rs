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

use crate::core::{fresh_ident, rename_lifetime};
use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::visit_mut::{self, VisitMut};
use syn::{
    Attribute, FnArg, GenericParam, Ident, ItemFn, Lifetime, Pat, PatType, ReturnType, Safety,
    Type, TypeParamBound,
};

pub(crate) fn handle_handler(function: &ItemFn) -> syn::Result<TokenStream> {
    let signature = &function.sig;
    let name = &signature.ident;
    if let Safety::Unsafe(token) = &signature.safety {
        return Err(syn::Error::new(
            token.span(),
            "a handler can't be `unsafe`: `send` calls it without an `unsafe` block. Make the function safe, and call the unsafe code from its body",
        ));
    }
    if let Some(param) = signature
        .generics
        .params
        .iter()
        .find(|p| !matches!(p, GenericParam::Lifetime(_)))
    {
        return Err(syn::Error::new(
            param.span(),
            "a handler can only be generic over lifetimes: `send` finds it from the type of its message, which must be known. To handle a generic message, implement `nject::Message` and `nject::Handler` by hand",
        ));
    }
    let mut arguments = signature.inputs.iter().map(|argument| match argument {
        FnArg::Typed(argument) => Ok(argument),
        FnArg::Receiver(receiver) => Err(syn::Error::new(
            receiver.span(),
            "`#[handler]` goes on a free function, which can't take `self`",
        )),
    });
    let Some(message) = arguments.next() else {
        return Err(syn::Error::new(
            signature.paren_token.span.join(),
            "a handler takes its message first: `fn handle(message: Message, dependency: &Dependency, ...)`",
        ));
    };
    let message = message?;
    let dependencies = arguments.collect::<syn::Result<Vec<_>>>()?;

    let function_lifetimes = signature
        .generics
        .params
        .iter()
        .filter_map(|p| match p {
            GenericParam::Lifetime(l) => Some(l.lifetime.ident.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    ensure_owned_message(&message.ty, &function_lifetimes)?;
    for dependency in &dependencies {
        if let Some(span) = impl_trait(&dependency.ty) {
            return Err(syn::Error::new(
                span,
                "a handler's dependency can't be `impl Trait`: the provider creates a value of a known type. Use that type, or a trait object (ex: `&dyn Trait`)",
            ));
        }
    }

    // The provider borrow: the lifetime of the struct, when it has dependencies. Without any, the
    // function borrows nothing: its lifetimes can only be `'static`.
    let tokens = function.to_token_stream();
    let borrow = (!dependencies.is_empty()).then(|| {
        Lifetime::new(
            &format!("'{}", fresh_ident(format_ident!("h"), &tokens)),
            Span::call_site(),
        )
    });
    let borrow_name = borrow
        .as_ref()
        .map_or_else(|| "static".to_owned(), |l| l.ident.to_string());
    let renamed = |ty: &Type| {
        function_lifetimes
            .iter()
            .fold(ty.to_token_stream(), |ty, lifetime| {
                rename_lifetime(ty, &lifetime.to_string(), &borrow_name)
            })
    };

    let fields = dependencies
        .iter()
        .enumerate()
        .map(|(i, dependency)| Field {
            name: field_name(dependency, i, &tokens),
            ty: renamed(&dependency.ty),
        })
        .collect::<Vec<_>>();
    let field_names = fields.iter().map(|f| &f.name).collect::<Vec<_>>();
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
    let output = match signature.asyncness {
        Some(token) => quote_spanned! {token.span()=>
            ::nject::__private::opaque!(::core::future::Future<Output = #returned>)
        },
        None => returned,
    };
    // The call, giving its value as the param.
    let call = quote! { #name(message, #(self.#field_names),*) };
    let call = match (&output_param, signature.asyncness) {
        (None, _) => call,
        (Some(_), None) => quote! { ::nject::__private::Itself::itself(#call) },
        (Some(_), Some(_)) => quote! { ::nject::__private::Returned::new(#call) },
    };

    let attrs = shared_attrs(&function.attrs);
    let message_ty = &message.ty;
    let struct_params = borrow.as_ref().map(|b| quote! { <#b> });
    let field_types = fields.iter().map(|f| {
        let (ty, borrow) = (&f.ty, &borrow);
        quote! { ::nject::__private::AtBorrow<#borrow, fn(&()) -> #ty> }
    });
    let struct_body = quote! { { #(#field_names: #field_types,)* } };
    let handler_lifetime = Lifetime::new("'prov", Span::call_site());
    let handler_ty = match &borrow {
        Some(_) => quote! { #name<#handler_lifetime> },
        None => quote! { #name },
    };
    // A second handler of the same message is a conflicting `Message` impl: reported on the type of
    // its message.
    let message_impl = quote_spanned! {message_ty.span()=>
        impl ::nject::Message for #message_ty
    };
    let comma = (borrow.is_some() && output_param.is_some()).then(|| quote!(,));
    let handler_header = match &borrow {
        Some(b) => {
            quote! { impl<#b #comma #output_param> ::nject::Handler<#message_ty> for #name<#b> #output_bound }
        }
        None => {
            quote! { impl<#output_param> ::nject::Handler<#message_ty> for #name #output_bound }
        }
    };

    // The struct takes the span of the function's name, which errors about creating it point to.
    let item = quote_spanned! {name.span()=>
        #(#attrs)*
        #[doc(hidden)]
        #[allow(non_camel_case_types)]
        #[::nject::injectable]
        pub struct #name #struct_params #struct_body
    };
    Ok(quote! {
        #function

        #item

        #(#attrs)*
        #message_impl {
            type Handler<#handler_lifetime> = #handler_ty;
        }

        #(#attrs)*
        #handler_header {
            type Output = #output;

            #[inline]
            fn handle(self, message: #message_ty) -> Self::Output {
                #call
            }
        }
    })
}

/// A dependency of the handler: a field of its struct.
struct Field {
    name: Ident,
    ty: TokenStream,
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
/// they exist with the function, and the lints it allows.
fn shared_attrs(attrs: &[Attribute]) -> Vec<Attribute> {
    attrs
        .iter()
        .filter(|a| a.path().is_ident("cfg") || a.path().is_ident("allow"))
        .cloned()
        .collect()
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
/// reported by Rust, on the `nject::Message` impl. It can't be `impl Trait` either.
fn ensure_owned_message(ty: &Type, function_lifetimes: &[Ident]) -> syn::Result<()> {
    if let Some(span) = impl_trait(ty) {
        return Err(syn::Error::new(
            span,
            "a handler's message can't be `impl Trait`: `send` finds the handler from the type of the message, which must be known",
        ));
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
    match borrows.found {
        Some(span) => Err(syn::Error::new(
            span,
            "a handler's message can't borrow: `send` takes it by value. Use an owned type (ex: `String` rather than `&str`), or `'static`",
        )),
        None => Ok(()),
    }
}
