#![no_std]
#![warn(missing_docs)]
#![allow(clippy::needless_doctest_main)]
#![doc = include_str!("../README.md")]
#![feature(
    type_info,
    const_trait_impl,
    const_cmp,
    generic_const_items,
    gca_const_items,
    gca_min_const_items,
    try_trait_v2
)]
// Lets `#[handler]` name the future of an `async fn` in the crate defining it, without that crate
// enabling `impl_trait_in_assoc_type` (see `__nject_opaque`).
#![cfg_attr(feature = "messaging", feature(allow_internal_unstable))]
#![allow(incomplete_features)]
#![cfg_attr(feature = "messaging", allow(internal_features))]

#[cfg(feature = "std")]
extern crate std;

use core::ops::{ControlFlow, Try};
use core::{fmt, iter::FusedIterator, marker::PhantomData};
use traversal::{Always, Flow, Until};

/// For internal purposes only. Not part of the public API: its items can change in any release.
#[doc(hidden)]
#[path = "private.rs"]
pub mod __private;
#[cfg(feature = "messaging")]
mod event;
mod init_context;
mod lazy;
mod lookup;
#[cfg(feature = "messaging")]
mod message;
mod nested;
mod partial;
mod resolve;
mod sequence;
mod short;
mod traversal;
mod type_selection;
mod view;

#[cfg(feature = "messaging")]
pub use event::{Publish, PublishNow, Publishing};
pub use lazy::Lazy;
#[cfg(feature = "std")]
pub use lazy::LazyLock;
#[cfg(feature = "messaging")]
pub use message::{Handler, Message};
#[cfg(all(feature = "macro", feature = "messaging"))]
pub use nject_macro::{handler, subscriber};
#[cfg(feature = "macro")]
pub use nject_macro::{init, inject, injectable, module, provider};

/// Runs the examples of the guide as doc tests. Its links are written for GitHub, so it isn't
/// part of the documentation.
#[cfg(doctest)]
#[doc = include_str!("../docs/guide.md")]
pub struct Guide;

/// Runs the examples of the messaging guide as doc tests, with the `messaging` feature.
#[cfg(all(doctest, feature = "messaging"))]
#[doc = include_str!("../docs/messaging.md")]
pub struct Messaging;

/// Provide a value for a specified type. Implemented by `#[provider]`, for the types it can provide
/// (ex: the values given by its `#[provide]` attributes).
/// ```rust
/// use nject::{injectable, provider};
///
/// struct DependencyToProvide {
///     value: i32,
/// }
///
/// struct SharedDependencyToProvide {
///     value: i32,
/// }
///
/// #[injectable]
/// struct Facade<'a>(DependencyToProvide, &'a SharedDependencyToProvide);
///
/// #[provider]
/// #[provide(DependencyToProvide, DependencyToProvide { value: 42 })]
/// struct Provider {
///     #[provide]
///     shared: SharedDependencyToProvide
/// }
///
/// let provider = Provider { shared: SharedDependencyToProvide { value: 123 } };
/// let facade: Facade = provider.provide();
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot provide `{Value}`",
    label = "`{Value}` is not provided by `{Self}`",
    note = "`{Self}` can provide types marked `#[injectable]`, types given by its `#[provide]` attributes, and types exported (`#[export]`) by the modules it imports"
)]
pub trait Provider<'prov, Value> {
    /// Provides a value of type `Value`.
    fn provide(&'prov self) -> Value;
}

/// Inject dependencies for a specific type and return its value. Implemented by the `injectable`
/// and `inject` macros.
/// ```rust
/// use nject::{injectable, provider};
///
/// struct Dependency {
///     value: i32,
/// }
///
/// #[injectable]
/// struct Facade {
///     #[inject(Dependency { value: 42 })]
///     dep: Dependency
/// }
///
/// #[provider]
/// struct Provider;
///
/// let _facade: Facade = Provider.provide();
/// ```
/// It can't be implemented manually: to create a value differently, give `#[inject(...)]` a
/// factory (ex: `#[inject(|name: &'prov str| Self(format!("Hello {name}")))]`).
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be provided by `{Provider}`",
    label = "`{Self}` is not provided by `{Provider}`",
    note = "`{Provider}` can provide types marked `#[injectable]`, types given by its `#[provide]` attributes, and types exported (`#[export]`) by the modules it imports"
)]
pub trait Injectable<'prov, Provider> {
    /// Creates the value, injecting its dependencies from `provider`.
    fn inject(provider: &'prov Provider) -> Self;
}

impl<'prov, P, T> Injectable<'prov, P> for T
where
    T: __private::Resolve<'prov, P, __private::Dep<T>, __private::Inject>,
{
    #[inline]
    fn inject(provider: &'prov P) -> Self {
        T::resolve(provider)
    }
}

/// Iterate over all the values of a type given to a provider: those exported (`#[export]`) by the
/// modules it imports, in import order and in the order each module writes them, then those given
/// by its `#[provide]` attributes, in the order they are written. The last value is the one the
/// provider provides.
/// Providers expose it through their `iter` method; use the trait to write code generic over providers.
/// ```rust
/// use nject::{Iterable, init, injectable, module, provider};
///
/// #[injectable]
/// #[module]
/// #[export(u8, 1)]
/// struct One;
///
/// #[injectable]
/// #[module]
/// #[export(u8, 2)]
/// struct Two;
///
/// #[injectable]
/// #[provider]
/// #[provide(u8, 3)]
/// struct Provider(#[import] One, #[import] Two);
///
/// fn sum<'prov>(provider: &'prov impl Iterable<'prov, u8>) -> u8 {
///     provider.iter().sum()
/// }
///
/// // Generic code can bound the iterator, ex: to send it to another thread.
/// fn sum_in_thread<'prov>(provider: &'prov impl Iterable<'prov, u8, Iter: Send>) -> u8 {
///     let values = provider.iter();
///     std::thread::scope(|s| s.spawn(move || values.sum()).join().unwrap())
/// }
///
/// let provider: Provider = init!();
/// assert_eq!(provider.iter::<u8>().collect::<Vec<_>>(), vec![1, 2, 3]);
/// assert_eq!(provider.provide::<u8>(), 3);
/// // Providers iterate with an [`Iter`]: it knows its length, and iterates from both ends.
/// assert_eq!(provider.iter::<u8>().len(), 3);
/// assert_eq!(provider.iter::<u8>().rev().collect::<Vec<_>>(), vec![3, 2, 1]);
/// assert_eq!(sum(&provider), 6);
/// assert_eq!(sum_in_thread(&provider), 6);
/// ```
/// With no matching sources the iterator is empty. A matching factory with a missing
/// dependency still fails to compile.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot iterate over `{T}`",
    label = "a source of `{T}` in `{Self}` misses a dependency, or `{Self}` isn't a provider",
    note = "iteration creates every source of `{T}` (none gives an empty iterator), so each of them needs its dependencies"
)]
pub trait Iterable<'prov, T> {
    /// The iterator over the values. It is an [`Iter`] for providers.
    ///
    /// It may borrow the provider: it is only required where the provider outlives `'prov`, so
    /// generic code can bound a provider for every borrow (ex: `for<'p> P: Iterable<'p, &'p T>`)
    /// without the provider being `'static`.
    type Iter: Iterator<Item = T>
    where
        Self: 'prov;

    /// Iterates over the values of type `T`: the exports of the imported modules, in import order
    /// and in the order each module writes them, then the `#[provide]`s, in the order they are
    /// written.
    fn iter(&'prov self) -> Self::Iter;

    /// For internal purposes only. Should not be used.
    /// The number of values of type `T`, for [`Iter`].
    ///
    /// Only evaluated when used: a hand-written implementation iterated by the `iter` method of
    /// a provider fails to compile, rather than iterating over nothing.
    #[doc(hidden)]
    const LEN: usize = panic!(
        "a hand-written `Iterable` can't be iterated by the `iter` method of a provider: call `Iterable::iter`"
    );

    /// For internal purposes only. Should not be used.
    /// Creates the value at `index` for [`Iter`], which checks `index < LEN`.
    ///
    /// Part of `Iterable` rather than of a separate trait so that errors about a missing source
    /// only mention `Iterable`. Never panics: iterating over unused values can be optimized out.
    #[doc(hidden)]
    fn nth_value(&'prov self, index: usize) -> Option<T> {
        let _ = index;
        None
    }

    /// Traverses the remaining range without repeating the indexed lookup for each value.
    #[doc(hidden)]
    #[inline]
    fn fold_values<B: Flow, const REV: bool>(
        &'prov self,
        range: traversal::Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        range.fold(init, f, |i| self.nth_value(i))
    }
}

/// A factory input that gets every source of `T`, as an [`Iter`]: `|values: All<T>| ...`.
///
/// It works in `#[inject]`, `#[provide]`, `#[export]` and `#[lazy]` factories, and visits the
/// sources in the same order as a provider's `iter` method, creating each value as it is consumed.
/// When a factory provides or exports `T` itself, `All<T>` visits only the sources before it, so
/// it can combine them without calling itself. A leaf module visits earlier imports, then its own
/// earlier exports. A module importing other modules uses its local matches first, and looks
/// outside only if there are none.
///
/// The input is never an `All`: the macros give it the iterator. To request a type of your own
/// named `All`, qualify it (ex: `self::All<T>`).
/// ```rust
/// use nject::{All, provider};
///
/// #[provider]
/// #[provide(u16, 80)]
/// #[provide(u16, 443)]
/// #[provide(Vec<u16>, |ports: All<u16>| ports.collect())]
/// struct App;
///
/// assert_eq!(App.provide::<Vec<u16>>(), [80, 443]);
/// ```
pub struct All<T>(core::convert::Infallible, PhantomData<T>);

/// A factory input that gets the previous source of the type its factory gives, to wrap it:
/// `|inner: Previous<T>| ...` in a factory giving `T`.
///
/// A `#[provide]` checks earlier provides, then imports. An `#[export]` checks earlier exports in
/// the same module, the modules it imports, then earlier imports in its parent. A `#[lazy]` field
/// gives `&T`, so its factory wraps an earlier reference with `Previous<&T>`. Without a previous
/// source, `T`'s injectable constructor can supply the value. An input of type `T` gets the same
/// value: `Previous<T>` states the intent, and checks that `T` is the type the factory gives.
///
/// The input is never a `Previous`: the macros give it the previous value. To request a type of
/// your own named `Previous`, qualify it (ex: `self::Previous<T>`).
/// ```rust
/// use nject::{Previous, module, provider};
/// use std::time::Duration;
///
/// #[module]
/// #[export(Duration, Duration::from_secs(1))]
/// struct Defaults;
///
/// #[provider]
/// #[provide(Duration, |delay: Previous<Duration>| delay * 2)]
/// struct App(#[import] Defaults);
///
/// assert_eq!(App(Defaults).provide::<Duration>(), Duration::from_secs(2));
/// ```
pub struct Previous<T>(core::convert::Infallible, PhantomData<T>);

/// The iterator over the values of type `T` given to a provider `P`: the exports of its imported
/// modules, then its `#[provide]`s (see [`Iterable`]). It is also the value of an [`All`] input.
/// Created by [`Iterable::iter`] (or a provider's `iter` method).
///
/// Values are created as they are iterated: skipped values (ex: with `nth` or `rev`) are not
/// created.
#[must_use = "iterators are lazy and do nothing unless consumed"]
pub struct Iter<'prov, P, T> {
    provider: &'prov P,
    front: usize,
    back: usize,
    marker: PhantomData<fn() -> T>,
}

impl<'prov, P, T> Iter<'prov, P, T>
where
    P: Iterable<'prov, T>,
{
    /// For internal purposes only. Should not be used.
    #[doc(hidden)]
    #[inline]
    pub fn new(provider: &'prov P) -> Self {
        Self {
            provider,
            front: 0,
            back: P::LEN,
            marker: PhantomData,
        }
    }

    /// Folds the remaining values from one end until `f` breaks. Like `next`, it consumes the
    /// values it visits and creates none after the break.
    #[inline(always)]
    fn try_fold_from<const REV: bool, B, F, R>(&mut self, init: B, mut f: F) -> R
    where
        F: FnMut(B, T) -> R,
        R: Try<Output = B>,
    {
        let range = traversal::Traversal::<REV> {
            start: self.front,
            end: self.back,
        };
        let mut visited = 0;
        let flow = self.provider.fold_values(
            range,
            Until(ControlFlow::Continue(init)),
            &mut |Until(acc), value| {
                visited += 1;
                Until(match acc {
                    ControlFlow::Continue(acc) => f(acc, value).branch(),
                    // Not reached: the traversal stops at the first break.
                    done => done,
                })
            },
        );
        if REV {
            self.back -= visited;
        } else {
            self.front += visited;
        }
        match flow.0 {
            ControlFlow::Continue(acc) => R::from_output(acc),
            ControlFlow::Break(residual) => R::from_residual(residual),
        }
    }
}

impl<'prov, P, T> Iterator for Iter<'prov, P, T>
where
    P: Iterable<'prov, T>,
{
    type Item = T;

    #[inline]
    fn next(&mut self) -> Option<T> {
        if self.front == self.back {
            return None;
        }
        self.front += 1;
        self.provider.nth_value(self.front - 1)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.back - self.front;
        (len, Some(len))
    }

    #[inline]
    fn nth(&mut self, n: usize) -> Option<T> {
        self.front += n.min(self.back - self.front);
        self.next()
    }

    #[inline]
    fn count(self) -> usize {
        self.len()
    }

    #[inline]
    fn last(mut self) -> Option<T> {
        self.next_back()
    }

    #[inline(always)]
    fn fold<B, F: FnMut(B, T) -> B>(self, init: B, mut f: F) -> B {
        let range = traversal::Traversal::<false> {
            start: self.front,
            end: self.back,
        };
        let f = &mut |Always(acc), value| Always(f(acc, value));
        self.provider.fold_values(range, Always(init), f).0
    }

    #[inline(always)]
    fn try_fold<B, F, R>(&mut self, init: B, f: F) -> R
    where
        F: FnMut(B, T) -> R,
        R: Try<Output = B>,
    {
        self.try_fold_from::<false, B, F, R>(init, f)
    }
}

impl<'prov, P, T> DoubleEndedIterator for Iter<'prov, P, T>
where
    P: Iterable<'prov, T>,
{
    #[inline]
    fn next_back(&mut self) -> Option<T> {
        if self.front == self.back {
            return None;
        }
        self.back -= 1;
        self.provider.nth_value(self.back)
    }

    #[inline]
    fn nth_back(&mut self, n: usize) -> Option<T> {
        self.back -= n.min(self.back - self.front);
        self.next_back()
    }

    #[inline(always)]
    fn rfold<B, F: FnMut(B, T) -> B>(self, init: B, mut f: F) -> B {
        let range = traversal::Traversal::<true> {
            start: self.front,
            end: self.back,
        };
        let f = &mut |Always(acc), value| Always(f(acc, value));
        self.provider.fold_values(range, Always(init), f).0
    }

    #[inline(always)]
    fn try_rfold<B, F, R>(&mut self, init: B, f: F) -> R
    where
        F: FnMut(B, T) -> R,
        R: Try<Output = B>,
    {
        self.try_fold_from::<true, B, F, R>(init, f)
    }
}

impl<'prov, P, T> ExactSizeIterator for Iter<'prov, P, T> where P: Iterable<'prov, T> {}

impl<'prov, P, T> FusedIterator for Iter<'prov, P, T> where P: Iterable<'prov, T> {}

// Not derived: the provider and the values don't need to implement these traits.
impl<P, T> Clone for Iter<'_, P, T> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            provider: self.provider,
            front: self.front,
            back: self.back,
            marker: PhantomData,
        }
    }
}

impl<P, T> fmt::Debug for Iter<'_, P, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Iter")
            .field("remaining", &(self.back - self.front))
            .finish_non_exhaustive()
    }
}
