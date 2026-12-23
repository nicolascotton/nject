//! Messages, and the functions handling them: see `#[handler]`.

use crate::OfBorrow;
use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll};

/// A message: a value that a provider's `send` or `send_now` method gives to its handler. Available
/// with the `messaging` feature.
///
/// `#[handler]` implements it for the type that a function takes first, with that function as its
/// handler: `send` returns the future of an `async fn`, and `send_now` the value of another function.
///
/// ```rust
/// use nject::{handler, provider};
///
/// struct Greet(&'static str);
///
/// #[handler]
/// fn greet(message: Greet, greeting: &String) -> String {
///     format!("{greeting}, {}!", message.0)
/// }
///
/// #[provider]
/// struct App(#[provide] String);
///
/// let app = App("Hello".to_owned());
/// assert_eq!(app.send_now(Greet("Ada")), "Hello, Ada!");
/// ```
///
/// A message has a single handler: a second function taking the same type is a conflicting
/// implementation of `Message`. It can borrow, and be generic, as can its handler:
///
/// ```rust
/// use nject::{handler, provider};
/// use std::fmt::Display;
///
/// struct Wrap<'a, T>(&'a T);
///
/// #[handler]
/// fn wrap<T: Display>(message: Wrap<'_, T>, prefix: &str) -> String {
///     format!("{prefix}{}", message.0)
/// }
///
/// #[provider]
/// #[provide(&str, "#")]
/// struct App;
///
/// assert_eq!(App.send_now(Wrap(&42)), "#42");
/// assert_eq!(App.send_now(Wrap(&"tag")), "#tag");
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` has no handler",
    label = "`{Self}` is not handled by any function",
    note = "mark the function handling `{Self}` with `#[handler]`: it takes the message first"
)]
pub trait Message: Sized {
    /// The handler of the message, created by a provider borrowed for `'prov`: a [`Handler`] if the
    /// function is an `async fn`, else a [`HandlerNow`].
    type Handler<'prov>;
}

/// Handles messages of type `M` (see [`Message`]) asynchronously: `#[handler]` implements it for a
/// struct holding the dependencies of an `async fn`, which a provider creates. Available with the
/// `messaging` feature.
#[diagnostic::on_unimplemented(
    message = "the handler of `{M}` isn't an `async fn`: `send` can't return its future",
    label = "`{M}` is handled by a function that isn't async",
    note = "send it with `send_now`, which returns the value of the function"
)]
pub trait Handler<M> {
    /// What the future of the handling function gives.
    type Output;

    /// Handles `message`, once awaited.
    fn handle(self, message: M) -> impl Future<Output = Self::Output>;
}

/// Handles messages of type `M` (see [`Message`]) without an executor: `#[handler]` implements it for
/// a struct holding the dependencies of a function that isn't async, which a provider creates.
/// Available with the `messaging` feature.
#[diagnostic::on_unimplemented(
    message = "the handler of `{M}` is an `async fn`: it can't run in `send_now`",
    label = "`{M}` is handled by an `async fn`",
    note = "send it with `send`, which returns the future of the function"
)]
pub trait HandlerNow<M> {
    /// The return type of the handling function.
    type Output;

    /// Handles `message`.
    fn handle_now(self, message: M) -> Self::Output;
}

/// For internal purposes only. Should not be used.
/// A type written as a function of the provider borrow `F` (ex: `fn(&()) -> &Config`, see
/// [`OfBorrow`]), at the borrow `'prov`. `#[handler]` writes the dependencies and the output of a
/// handler with it: their elided lifetimes, including those hidden in paths (ex: `View` for a
/// `View<'a>`), borrow the provider, as in factory inputs.
#[doc(hidden)]
pub type AtBorrow<'prov, F> = <F as OfBorrow<&'prov ()>>::Value;

/// For internal purposes only. Should not be used.
/// `Self`, as an associated type. The output of a handler is given through a param bound to it, so
/// that the impl for a public message doesn't name it: it can be a private type, which an
/// associated type of a public impl can't name (E0446). Bounds can.
///
/// Such a type must not be a projection alone: rustc couldn't prove the param `Sized` before
/// normalizing the projection, which can need that param in turn.
#[doc(hidden)]
pub trait Itself {
    type Itself;
    /// The value, as the param: in the impl bound to it, rustc doesn't know they are the same type.
    fn itself(self) -> Self::Itself;
}

impl<T> Itself for T {
    type Itself = T;
    #[inline(always)]
    fn itself(self) -> T {
        self
    }
}

/// For internal purposes only. Should not be used.
/// A future giving the output of `F` as the param bound to it (see [`Itself`]): the future of an
/// async handler.
#[doc(hidden)]
pub struct Returned<F>(F);

impl<F> Returned<F> {
    #[inline(always)]
    pub fn new(future: F) -> Self {
        Self(future)
    }
}

impl<F: Future> Future for Returned<F> {
    type Output = <F::Output as Itself>::Itself;

    #[inline(always)]
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        // SAFETY: the future is pinned with the wrapper: it is never moved out of it.
        let future = unsafe { self.map_unchecked_mut(|returned| &mut returned.0) };
        future.poll(cx).map(Itself::itself)
    }
}
