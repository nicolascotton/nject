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
    gca_min_const_items
)]
#![allow(incomplete_features)]

use core::{fmt, iter::FusedIterator, marker::PhantomData};

mod init_context;
mod type_selection;
pub use init_context::WithModules;
/// For internal purposes only. Not part of the public API: its items can change in any release.
#[doc(hidden)]
#[path = "private.rs"]
pub mod __private;

/// The intermediate provider type of [`init!`] for a list of modules, for `where` bounds in
/// generic code.
///
/// Using this macro insulates generic bounds from the internal tree shape inside
/// [`WithModules`], especially when listing three or more modules.
/// ```rust
/// use nject::{Provider, init, injectable, module, with_modules};
///
/// #[injectable]
/// #[module]
/// #[export(u8, 1)]
/// struct M1<T>(#[inject(core::marker::PhantomData)] core::marker::PhantomData<T>);
///
/// #[injectable]
/// #[module]
/// #[export(u16, 2)]
/// struct M2;
///
/// #[injectable]
/// #[module]
/// #[export(u32, 3)]
/// struct M3;
///
/// #[injectable]
/// struct Out(u8, u16, u32);
///
/// fn build<T>() -> Out
/// where
///     for<'p> with_modules!('p, M1<T>): Provider<'p, M2>,
///     for<'p> with_modules!('p, M1<T>, M2): Provider<'p, M3>,
///     for<'p> with_modules!('p, M1<T>, M2, M3): Provider<'p, Out>,
/// {
///     init!(M1<T>, M2, M3)
/// }
///
/// let out = build::<String>();
/// assert_eq!((out.0, out.1, out.2), (1, 2, 3));
/// ```
#[macro_export]
macro_rules! with_modules {
    ($lt:lifetime $(,)?) => {
        $crate::WithModules<()>
    };
    ($lt:lifetime, $($m:ty),+ $(,)?) => {
        $crate::WithModules<$crate::with_modules!(@fold [$($crate::with_modules!(@ref $lt, $m)),+])>
    };
    (@ref $lt:lifetime, $m:ty) => {
        &$lt $m
    };
    (@fold [$one:ty]) => {
        $one
    };
    (@fold [$($items:ty),+]) => {
        $crate::with_modules!(@pair [] [$($items),+])
    };
    (@pair [$($acc:ty),*] [$a:ty, $b:ty $(, $rest:ty)*]) => {
        $crate::with_modules!(@pair [$($acc,)* ($a, $b)] [$($rest),*])
    };
    (@pair [$($acc:ty),*] [$last:ty]) => {
        $crate::with_modules!(@fold [$($acc,)* $last])
    };
    (@pair [$($acc:ty),*] []) => {
        $crate::with_modules!(@fold [$($acc),*])
    };
}

#[cfg(feature = "macro")]
pub use nject_macro::{init, inject, injectable, module, provider};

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

/// Inject dependencies for a specific type and return its value. Should be used with the `injectable` macro for a better experience.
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
/// It can also be implemented manually:
/// ```rust
/// use nject::{Injectable, Provider, provider};
///
/// struct Greeting(String);
///
/// impl<'prov, P> Injectable<'prov, P> for Greeting
/// where
///     P: Provider<'prov, &'prov str>,
/// {
///     fn inject(provider: &'prov P) -> Self {
///         Greeting(format!("Hello {}", provider.provide()))
///     }
/// }
///
/// #[provider]
/// #[provide(&'prov str, "world")]
/// struct Prov;
///
/// let greeting: Greeting = Prov.provide();
/// assert_eq!(greeting.0, "Hello world");
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be provided by `{Provider}`",
    label = "`{Self}` is not provided by `{Provider}`",
    note = "`{Provider}` can provide types marked `#[injectable]`, types given by its `#[provide]` attributes, and types exported (`#[export]`) by the modules it imports"
)]
pub trait Injectable<'prov, Provider> {
    /// Creates the value, injecting its dependencies from `provider`.
    fn inject(provider: &'prov Provider) -> Self;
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
// A provider without sources has no impl. With sources, a missing source is reported by
// `Exported`, but rustc can report a missing dependency of an export with this message: when the
// export is one of several sources, it stops at the provider's `ProvideAt` for the dependency.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot iterate over `{T}`",
    label = "`{T}` is not given by a `#[provide]` of `{Self}` or exported by the modules it imports, or one of its sources misses a dependency",
    note = "iteration covers the types given by the `#[provide]` attributes of `{Self}` and exported (`#[export]`) by the modules it imports, created with their dependencies"
)]
pub trait Iterable<'prov, T> {
    /// The iterator over the values. It is an [`Iter`] for providers.
    type Iter: Iterator<Item = T>;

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
}

/// The iterator over the values of type `T` given to a provider `P`: the exports of its imported
/// modules, then its `#[provide]`s (see [`Iterable`]).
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
