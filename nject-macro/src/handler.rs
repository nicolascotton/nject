//! `#[handler]`: makes a function the handler of the message it takes first.
//!
//! The function stays as written. The attribute adds a struct named like the function (in the type
//! namespace, which a function doesn't use), holding its dependencies: every argument after the
//! message. The struct is `#[injectable]`, so a provider creates it, and it is the
//! `nject::Handler` of the message, calling the function. The message's `nject::Message` impl
//! names it, so that a provider's `send` method finds it from the message's type.
//!
//! A function that isn't async gets an `nject::HandlerNow` impl instead, for `send_now`: stable Rust
//! can't name the future of an `async fn` as an associated type, which one trait for both would
//! need. The future is the return type of `Handler::handle`, and `Output` what it gives, which can't
//! be `impl Trait` for the same reason.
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
//!     type Output = AtBorrow<'h, fn(&()) -> Result<(), Error>>;
//!     fn handle(self, message: Complete) -> impl Future<Output = Self::Output> {
//!         complete(message, self.store)
//!     }
//! }
//! ```
//!
//! A dependency, or the output, is written as a function of the provider borrow (see
//! `nject::AtBorrow`): Rust's elision then ties its elided lifetimes, including those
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
mod params;
mod ties;

use crate::core::{elide_to_prov, fresh_ident, rename_lifetime};
pub(crate) use attrs::without_injects;
use attrs::{configures, is_inject, mentions_inject, shared_attrs};
use borrowed::Borrowed;
use params::{Params, ensure_found_by_message};
use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::{
    Attribute, FnArg, Ident, ItemFn, Lifetime, Pat, PatType, ReturnType, Safety, Signature, Type,
};
use ties::ensure_ties_are_free;

/// The function, with the struct holding its dependencies and the impls making it the handler of its
/// message.
pub(crate) fn expand(function: &ItemFn) -> syn::Result<TokenStream> {
    let signature = &function.sig;
    let name = &signature.ident;
    ensure_callable(signature)?;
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
        return Err(syn::Error::new(
            attr.span(),
            "the provider gives the message to its handler: it isn't injected. `#[inject(..)]` goes on the dependencies after it",
        ));
    }

    let function_lifetimes = signature
        .generics
        .lifetimes()
        .map(|l| l.lifetime.ident.clone())
        .collect::<Vec<_>>();
    if let Some(span) = impl_trait(&message.ty) {
        return Err(syn::Error::new(
            span,
            "a handler's message can't be `impl Trait`: a provider finds the handler from the type of the message. Name the type it holds with a generic parameter (ex: `fn save<T: Entity>(message: Save<T>)`)",
        ));
    }
    ensure_found_by_message(&signature.generics, &message.ty)?;
    if let Some(span) = dependencies.iter().find_map(|d| impl_trait(&d.ty)) {
        return Err(syn::Error::new(
            span,
            "a handler's dependency can't be `impl Trait`: the provider creates a value of a known type. Use that type, or a trait object (ex: `&dyn Trait`)",
        ));
    }
    let tied = ensure_ties_are_free(signature, &message.ty, &dependencies)?;

    // The provider borrow: the lifetime of the struct, when it has dependencies. Without any, a
    // handler borrows nothing: its lifetimes can only be `'static`.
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
    // The message, at any lifetimes: the function's lifetimes that it names are its own, rather than
    // the provider borrow.
    let borrowed = Borrowed::new(&message.ty, &function_lifetimes, &tokens);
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
    // What the function returns, as the impls write it. Its elided lifetimes are those of the
    // message, if it borrows: Rust accepts them only when a single argument does.
    let returned = match &signature.output {
        ReturnType::Default => quote! { () },
        ReturnType::Type(_, ty) => {
            let ty = rename(borrowed.rename(ty.to_token_stream()));
            let elided = borrowed.lifetimes.first().map(|(fresh, _)| fresh);
            match elided.or(borrow.as_ref()) {
                Some(borrow) => quote! { ::nject::AtBorrow<#borrow, fn(&()) -> #ty> },
                None => ty,
            }
        }
    };
    // It is given through a param bound to it, so that a private type it names doesn't make the
    // public impls name it (see `nject::Itself`).
    let output_param = fresh_ident(format_ident!("NjectOutput"), &tokens);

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
        quote! { ::nject::AtBorrow<#borrow, fn(&()) -> #ty> }
    });
    let field_injects = fields.iter().map(|f| &f.injects);
    let field_cfgs = fields.iter().map(|f| &f.cfgs).collect::<Vec<_>>();
    // A struct whose fields `#[cfg]` can remove still borrows the provider: its lifetime would be
    // unused.
    let phantom = fields.iter().any(|f| !f.cfgs.is_empty()).then(|| {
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
    // of a public message names it, which Rust rejects where a private one isn't visible (ex: sending
    // in another crate).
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

    let handler_trait = match signature.asyncness {
        Some(_) => quote! { ::nject::Handler },
        None => quote! { ::nject::HandlerNow },
    };
    // The param of `handle` giving the message, unless it would shadow the function it calls (a
    // handler named `message`).
    let message_arg = fresh_ident(format_ident!("message"), &name.to_token_stream());
    let message_ty = &borrowed.ty;
    let lifetimes = borrowed.lifetimes.iter().map(|(fresh, _)| fresh);
    let message_params = generics(
        lifetimes
            .clone()
            .map(ToTokens::to_token_stream)
            .chain(declared.iter().cloned()),
    );
    let through_handler = params.on_handler_only.then(|| {
        quote! { for<#borrow> #struct_ty: #handler_trait<#message_ty> }
    });
    let message_bounds = params.on_message.iter().cloned().chain(through_handler);
    let message_bounds = where_clause(&message_bounds.collect::<Vec<_>>());
    // A second handler of the same message is a conflicting `Message` impl: reported on the type of
    // its message.
    let message_impl = quote_spanned! {message_ty.span()=>
        impl #message_params ::nject::Message for #message_ty #message_bounds
    };
    let handler_params = generics(
        borrow
            .iter()
            .chain(lifetimes)
            .map(ToTokens::to_token_stream)
            .chain(declared.iter().cloned())
            .chain([output_param.to_token_stream()]),
    );
    let handler_bounds = &params.on_handler;
    // The call, giving its value as the output param (see `nject::Itself`).
    let call = quote! { #name(#message_arg, #(#(#field_cfgs)* self.#field_names),*) };
    let handle = match signature.asyncness {
        None => quote! {
            fn handle_now(self, #message_arg: #message_ty) -> Self::Output {
                ::nject::Itself::itself(#call)
            }
        },
        Some(token) => {
            // The future of a function tying its arguments names a lifetime that the impl doesn't
            // have. A block awaiting it only holds the arguments, at their own.
            let call = match tied {
                true => quote! { async move { #call.await } },
                false => call,
            };
            let future = quote_spanned! {token.span()=>
                impl ::core::future::Future<Output = Self::Output>
            };
            quote! {
                fn handle(self, #message_arg: #message_ty) -> #future {
                    ::nject::Returned::new(#call)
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

        #(#attrs)*
        #message_impl {
            type Handler<#handler_lifetime> = #handler_ty;
        }

        #(#attrs)*
        impl #handler_params #handler_trait<#message_ty> for #struct_ty
            where #(#handler_bounds,)* #returned: ::nject::Itself<Itself = #output_param>,
        {
            type Output = #output_param;

            #[inline]
            #handle
        }
    })
}

/// A provider can call the function, and name what it gives.
fn ensure_callable(signature: &Signature) -> syn::Result<()> {
    if let Safety::Unsafe(token) = &signature.safety {
        return Err(syn::Error::new(
            token.span(),
            "a handler can't be `unsafe`: a provider calls it without an `unsafe` block. Make the function safe, and call the unsafe code from its body",
        ));
    }
    if let ReturnType::Type(_, ty) = &signature.output
        && let Some(span) = impl_trait(ty)
    {
        let future = match signature.asyncness {
            Some(_) => "",
            None => ". To return a future, make it an `async fn`",
        };
        return Err(syn::Error::new(
            span,
            format!(
                "a handler can't return `impl Trait`: stable Rust can't name its type. Name it, or box it (ex: `Box<dyn Iterator<Item = u8> + '_>`){future}"
            ),
        ));
    }
    Ok(())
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
