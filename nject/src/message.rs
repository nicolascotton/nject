//! Messages, and the functions handling them: see `#[handler]`.

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll};

/// A message: a value that a provider's `send` method gives to its [`Handler`]. Available with the
/// `messaging` feature.
///
/// `#[handler]` implements it for the type that a function takes first, with that function as its
/// handler:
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
/// assert_eq!(app.send(Greet("Ada")), "Hello, Ada!");
/// ```
///
/// A message has a single handler: a second function taking the same type is a conflicting
/// implementation of `Message`. To handle a message that `#[handler]` can't (ex: a generic one),
/// implement it by hand, with an [`Injectable`](crate::Injectable) handler:
///
/// ```rust
/// use nject::{Handler, Message, injectable, provider};
///
/// struct Wrap<T>(T);
///
/// #[injectable]
/// struct WrapHandler<'a> {
///     prefix: &'a str,
/// }
///
/// impl<T: std::fmt::Display> Message for Wrap<T> {
///     type Handler<'prov> = WrapHandler<'prov>;
/// }
///
/// impl<T: std::fmt::Display> Handler<Wrap<T>> for WrapHandler<'_> {
///     type Output = String;
///
///     fn handle(self, message: Wrap<T>) -> String {
///         format!("{}{}", self.prefix, message.0)
///     }
/// }
///
/// #[provider]
/// #[provide(&str, "#")]
/// struct App;
///
/// assert_eq!(App.send(Wrap(42)), "#42");
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` has no handler",
    label = "`{Self}` is not handled by any function",
    note = "mark the function handling `{Self}` with `#[handler]`: it takes the message first"
)]
pub trait Message: Sized {
    /// The handler of the message, created by a provider borrowed for `'prov`.
    type Handler<'prov>: Handler<Self>;
}

/// Handles messages of type `M` (see [`Message`]): `#[handler]` implements it for a struct holding
/// the dependencies of the handling function, which a provider creates. Available with the
/// `messaging` feature.
pub trait Handler<M> {
    /// What handling a message gives: the return type of the handling function, which is a future
    /// for an `async fn`.
    type Output;

    /// Handles `message`.
    fn handle(self, message: M) -> Self::Output;
}

/// `Self`, as an associated type. A type is given through a param bound to it, so that the public
/// impls giving it don't name it: it can name private types (ex: the output of a handler of a public
/// message, the event of a subscriber, the modules of a list of subscribers), which an associated
/// type of a public impl can't (E0446). Bounds can.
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

/// For internal purposes only. Should not be used.
///
/// `impl Bounds`, for the `Output` of a [`Handler`] when it can't be named (ex: the future of an
/// `async fn`). Its expansion can use `impl Trait` in an associated type, which is unstable,
/// without the crate defining the handler enabling the feature.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unstable(impl_trait_in_assoc_type)]
macro_rules! __nject_opaque {
    ($($bounds:tt)*) => { impl $($bounds)* };
}
