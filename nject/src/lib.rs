#![no_std]
#![warn(missing_docs)]
#![allow(clippy::needless_doctest_main)]
#![doc = include_str!("../README.md")]

#[cfg(feature = "std")]
extern crate std;

use core::{fmt, iter::FusedIterator, marker::PhantomData};

mod lazy;
#[cfg(feature = "messaging")]
mod message;
pub use lazy::Lazy;
#[cfg(feature = "std")]
pub use lazy::LazyLock;
#[doc(hidden)]
pub use lazy::{Cache, OwnerOf};
#[doc(hidden)]
#[cfg(feature = "messaging")]
pub use message::{AtBorrow, Itself, Returned};
#[cfg(feature = "messaging")]
pub use message::{Handler, HandlerNow, Message};
#[cfg(all(feature = "macro", feature = "messaging"))]
pub use nject_macro::handler;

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

#[cfg(feature = "macro")]
#[doc(hidden)]
pub use nject_macro::{
    __nject_finalize_imports, InjectableHelperAttr, ModuleHelperAttr, ProviderHelperAttr,
    ScopeHelperAttr,
};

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

/// Import exportations made from a module. Implemented by `#[provider]` for its fields marked
/// `#[import]`.
/// ```rust
/// use nject::{init, injectable, provider};
///
/// mod sub {
///     use nject::{injectable, module};
///
///     #[injectable]
///     struct InternalType(#[inject(123)] i32); // Not visible outside of module.
///
///     #[injectable]
///     pub struct Facade<'a> {
///         hidden: &'a InternalType
///     }
///
///     #[injectable]
///     #[module]
///     pub struct SubModule {
///         #[export]
///         hidden: InternalType
///     }
/// }
///
/// #[injectable]
/// #[provider]
/// struct Provider(#[import] sub::SubModule);
///
/// fn main() {
///     let provider: Provider = init!();
///     let facade = provider.provide::<sub::Facade>();
/// }
/// ```
pub trait Import<Module> {
    /// The imported module.
    fn reference(&self) -> &Module;
}

/// For internal purposes only. Should not be used.
/// Creates the value of the `N`-th type exported on a module struct (see [`Export`]).
///
/// `N` tells the exports apart: types alone could overlap for some generic args (ex: `T` and
/// `u8` exported by a `Module<T>`).
#[doc(hidden)]
pub trait RefInjectable<'prov, const N: usize, Value, Provider> {
    fn inject(&'prov self, provider: &'prov Provider) -> Value;
}

// A module imported by reference (`#[import] &'a Module`). `&'prov self` implies that it outlives
// the borrow: a bound stating it would require it to be `'static` in a bound for every borrow.
impl<'prov, const N: usize, Value, Provider, Module> RefInjectable<'prov, N, Value, Provider>
    for &Module
where
    Module: RefInjectable<'prov, N, Value, Provider>,
{
    #[inline]
    fn inject(&'prov self, provider: &'prov Provider) -> Value {
        (**self).inject(provider)
    }
}

// A module imported by mutable reference (`#[import] &'a mut Module`) is only read.
impl<'prov, const N: usize, Value, Provider, Module> RefInjectable<'prov, N, Value, Provider>
    for &mut Module
where
    Module: RefInjectable<'prov, N, Value, Provider>,
{
    #[inline]
    fn inject(&'prov self, provider: &'prov Provider) -> Value {
        (**self).inject(provider)
    }
}

/// For internal purposes only. Should not be used.
/// Creates the `index`-th value exported for the `N`-th type exported on a module struct
/// (see [`RefInjectable`]).
#[doc(hidden)]
pub trait RefIterable<'prov, const N: usize, Value, Provider> {
    fn inject(&'prov self, provider: &'prov Provider, index: usize) -> Value;
}

impl<'prov, const N: usize, Value, Provider, Module> RefIterable<'prov, N, Value, Provider>
    for &Module
where
    Module: RefIterable<'prov, N, Value, Provider>,
{
    #[inline]
    fn inject(&'prov self, provider: &'prov Provider, index: usize) -> Value {
        (**self).inject(provider, index)
    }
}

impl<'prov, const N: usize, Value, Provider, Module> RefIterable<'prov, N, Value, Provider>
    for &mut Module
where
    Module: RefIterable<'prov, N, Value, Provider>,
{
    #[inline]
    fn inject(&'prov self, provider: &'prov Provider, index: usize) -> Value {
        (**self).inject(provider, index)
    }
}

/// For internal purposes only. Should not be used.
/// Creates the value of the `N`-th `#[provide]` of a provider. The provider implements
/// [`Provider`] for the last source of each type, and iterates over all of them (see
/// [`Iterable`]).
#[doc(hidden)]
pub trait ProvideAt<'prov, const N: usize, Value> {
    fn provide_at(&'prov self) -> Value;
}

/// Iterate over all the values of a type given to a provider: those exported by the modules it
/// imports (`#[export(...)]` on the module struct), in import order, then those given by its
/// `#[provide]` attributes, in the order they are written. The last value is the one the provider
/// provides.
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
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot iterate over `{T}`",
    label = "`{T}` is not given by a `#[provide]` of `{Self}` or exported by the modules it imports",
    note = "iteration covers the types given by the `#[provide]` attributes of `{Self}` and exported with `#[export(...)]` on the struct of the modules it imports"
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

    /// Iterates over the values of type `T`: the exports of the imported modules, in import
    /// order, then the `#[provide]`s, in the order they are written.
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
    /// Creates the value at `index`, or `None` from `LEN`, for [`Iter`].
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

/// A factory input that gets every value of `T`, as an [`Iter`]: `|values: All<T>| ...`.
///
/// It works in the factories of `#[inject]`, `#[provide]`, `#[export]`, `#[lazy]` and scope
/// fields, and iterates like the provider's `iter` method: the exports of the imported modules,
/// in import order, then the `#[provide]`s, each value created as it is reached.
///
/// The input is never an `All`: the macros give it the iterator. The type itself only names the
/// input, so it must be imported. To request a type of your own named `All`, qualify it (ex:
/// `self::All<T>`).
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
///
/// A factory giving `T` can't iterate over `T`: it would be one of the values.
/// ```compile_fail
/// use nject::{All, provider};
///
/// #[provider]
/// #[provide(u16, 80)]
/// #[provide(u16, |ports: All<u16>| ports.sum())]
/// struct App;
/// ```
pub struct All<T>(core::convert::Infallible, PhantomData<T>);

/// For internal purposes only. Should not be used.
/// Checks that a factory input written `All<T>` names [`All`]. The macros replace the input, so
/// the check also keeps the import used.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not `nject::All`",
    label = "a factory input named `All` gets every value of its type",
    note = "import `nject::All`, or qualify a type of your own named `All` (ex: `self::All<T>`)"
)]
pub trait IsAll {
    const CHECK: ();
}

impl<T> IsAll for All<T> {
    const CHECK: () = ();
}

/// For internal purposes only. Should not be used.
/// The `N`-th type exported on a module struct. The type is written in the module's scope,
/// so providers can name it through the module type, whatever the path used to import it.
///
/// Only an export borrowing generic params of the module for the provider borrow (ex: `&'prov T`)
/// requires them to outlive `'prov`: a bound for every borrow (`for<'p>`, ex: in generic code)
/// only satisfies it if they are `'static`.
///
/// `Provider` is the importing provider. It does not change the exported type, but makes the
/// trait reference local to the provider's crate: without a local type, coherence cannot rely
/// on impls from other crates and would consider the exports of imported modules as
/// overlapping with the provider's blanket impl.
#[doc(hidden)]
pub trait Export<'prov, const N: usize, Provider> {
    type Ty;
}

/// For internal purposes only. Should not be used.
/// Implemented only when `Self` and `Other` are the same type. Exports and `#[provide]`s written on
/// different structs are merged by type name (paths are ignored), so those with the same name must
/// be the same type.
/// ```compile_fail,E0277
/// use nject::{init, injectable, provider};
///
/// mod one {
///     use nject::{injectable, module};
///     pub trait Greeter {}
///     #[injectable]
///     struct One;
///     impl Greeter for One {}
///     #[injectable]
///     #[module]
///     #[export(&'prov dyn Greeter, &self.0)]
///     pub struct OneModule(One);
/// }
///
/// mod two {
///     use nject::{injectable, module};
///     pub trait Greeter {} // A different trait, with the same name.
///     #[injectable]
///     struct Two;
///     impl Greeter for Two {}
///     #[injectable]
///     #[module]
///     #[export(&'prov dyn Greeter, &self.0)]
///     pub struct TwoModule(Two);
/// }
///
/// #[injectable]
/// #[provider]
/// struct Provider(#[import] one::OneModule, #[import] two::TwoModule);
///
/// let provider: Provider = init!();
/// let _ = provider.iter::<&dyn one::Greeter>().count();
/// ```
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` and `{Other}` are different types given with the same name",
    label = "gives `{Self}`, a different type than `{Other}` with the same name",
    note = "exports and `#[provide]`s written on different structs (modules, provider) are merged by type name, ignoring paths (`crate::model::User` and `User` are merged), so those with the same name must be the same type",
    note = "give one of the types a distinct name with a type alias (ex: `pub type HttpConfig = http::Config;`) and export or provide it with that name"
)]
pub trait SameExport<Other> {
    fn into_same(self) -> Other;
}

impl<T> SameExport<T> for T {
    #[inline(always)]
    fn into_same(self) -> T {
        self
    }
}

/// For internal purposes only. Should not be used.
/// A type written as a function of the provider borrow `F` (`for<'b> fn(&'b ()) -> T`), at the
/// borrow of `C` (`&'prov ()`). Unlike the type, the function is valid in bounds without the
/// generic params it uses outliving the borrow: else a bound for every borrow (`for<'p>`, ex: in
/// generic code) would require them to be `'static`. Written as the return type of a function, a
/// factory input elides its lifetimes to the borrow, even one hidden in a path (`Wrapper` gives
/// `Wrapper<'prov>`), while keeping higher-ranked ones (`&str` in `fn(&str)`).
#[doc(hidden)]
pub trait OfBorrow<C> {
    /// The type at the borrow of `C`.
    type Value;
}

impl<'prov, F: FnOnce(&'prov ()) -> V, V> OfBorrow<&'prov ()> for F {
    type Value = V;
}

/// For internal purposes only. Should not be used.
/// Provides a factory input, for the bounds of generated factories. `F` is the type of the input
/// as a function of the provider borrow (see [`OfBorrow`]).
#[doc(hidden)]
pub trait ProvideInput<'prov, F: OfBorrow<&'prov ()>> {
    fn provide_input(&'prov self) -> F::Value;
}

impl<'prov, P: Provider<'prov, F::Value>, F: OfBorrow<&'prov ()>> ProvideInput<'prov, F> for P {
    #[inline(always)]
    fn provide_input(&'prov self) -> F::Value {
        self.provide()
    }
}

/// For internal purposes only. Should not be used.
/// Calls the factory of an injectable with one of its inputs, for an input using the generic params
/// of the injectable. The factory is higher-ranked over the provider borrow: there, the input's
/// type (ex: `&'b Wrapper<T>`) needs no bound for them to outlive `'prov`, so the injectable can be
/// bound for every provider borrow (`for<'p>`, ex: in generic code) without being `'static`. Unlike
/// a provider's or a module's factory, an injectable's has no `&'prov self` implying it.
#[doc(hidden)]
#[inline(always)]
pub fn with_input<'prov, P: ProvideInput<'prov, F>, F: for<'b> OfBorrow<&'b ()>, R>(
    provider: &'prov P,
    factory: impl for<'b> FnOnce(<F as OfBorrow<&'b ()>>::Value) -> R,
) -> R {
    factory(provider.provide_input())
}

/// For internal purposes only. Should not be used.
/// Creates the value of `init!` from its last intermediate provider. Its message explains
/// how to list modules when one of them is created from the exports of another.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`init!` cannot create `{Value}`",
    label = "cannot create `{Value}` from the modules listed here",
    note = "`init!` creates the listed modules in order, each from the exports of the modules listed before it, then creates `{Value}`",
    note = "if a module is created from the exports of another module, list both modules, dependencies first: `init!(FirstModule, SecondModule)`",
    note = "if a module keeps references to the exports of another module, use the block form: `init! {{ let provider: Provider = FirstModule, SecondModule<'_>; }}`"
)]
pub trait InitProvider<'prov, Value> {
    fn init(&'prov self) -> Value;
}

impl<'prov, Value, P> InitProvider<'prov, Value> for P
where
    P: Provider<'prov, Value>,
{
    #[inline(always)]
    fn init(&'prov self) -> Value {
        self.provide()
    }
}

/// For internal purposes only. Should not be used.
/// Associates a module type (whatever its generic args) to a unique marker type.
#[doc(hidden)]
pub trait ModuleFamily {
    type Family;
}

/// For internal purposes only. Should not be used.
/// Like [`Import`], but keyed by the module family: a provider imports at most one module
/// of a given family, which lets the associated `Module` type determine the module's
/// generic args.
#[doc(hidden)]
pub trait ImportFamily<Family> {
    type Module;
    fn reference(&self) -> &Self::Module;
}
