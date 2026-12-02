//! Providing and iterating the exports of a type, by comparing types rather than grouping them by
//! type name (`type-id-iteration` feature, nightly only).
//!
//! Types are compared at compile time ([`same`], ignoring lifetimes), in const items ([`SAME`],
//! [`LAST`], [`ANY`]) that a provider's impls use in their bounds through `gca!` ("generic const
//! args"): a bound only names a const item, whose value selects an impl.
//!
//! A provider implements [`crate::Iterable`] once, for every type `T`. For each export of an
//! imported module, [`SAME`] selects an [`IterateIf`] impl ([`Bool`]):
//! - `Bool<true>`: the export's values are iterated. The impl only exists when the export's type
//!   is exactly `T`, lifetimes included: a caller can't get a value with a longer lifetime than
//!   the provider's, and no value is cast.
//! - `Bool<false>`: the export is skipped.
//!
//! A provider also implements [`crate::Provider`] once, for every type `T`, in two steps:
//! - [`LAST`] gives the number of the last `#[provide]` of type `T` among the provider's
//!   ([`ExportTree`], `0` if none), and selects the provider's [`ProvideAttr`] impl: the
//!   `#[provide]`'s value (exactly `T`, lifetimes included), or for `0` the next step.
//! - [`LAST`] gives the number of the last export of type `T` among the provider's exports, and
//!   selects the provider's [`ProvideAt`] impl: the export's value (exactly `T`, lifetimes
//!   included), or `T` as an injectable.
//!
//! A `#[provide]` thus wins over exports and injectables, and the last export or `#[provide]` of a
//! type wins over the others.

use crate::{Injectable, Provider, RefInjectable, RefIterable};
use core::marker::PhantomData;
use core::marker::gca;

/// For internal purposes only. Should not be used.
/// Whether `A` and `B` are the same type, at compile time, ignoring lifetimes.
#[doc(hidden)]
pub const fn same<A: ?Sized, B: ?Sized>() -> bool {
    core::mem::type_info::of::<A>() == core::mem::type_info::of::<B>()
}

/// For internal purposes only. Should not be used.
/// [`same`], as a const item usable in bounds with `gca!`.
#[doc(hidden)]
pub const SAME<A: ?Sized, B: ?Sized>: bool = same::<A, B>();

/// For internal purposes only. Should not be used.
/// The greater of two export numbers: with each export's number if its type matches (`0`
/// otherwise), the maximum is the number of the last matching export.
#[doc(hidden)]
pub const fn last_export(a: usize, b: usize) -> usize {
    if a > b { a } else { b }
}

/// For internal purposes only. Should not be used.
/// The export number `N` (from 1) of a provider, of type `V`, in an [`ExportTree`].
#[doc(hidden)]
pub struct Leaf<V, const N: usize>(PhantomData<fn() -> V>);

/// For internal purposes only. Should not be used.
/// Two branches of an [`ExportTree`]. The tree is balanced: computing its constants takes a depth
/// growing with the logarithm of the number of exports.
#[doc(hidden)]
pub struct Node<L, R>(PhantomData<(L, R)>);

/// For internal purposes only. Should not be used.
/// The exports of a provider, compared with the type `T`.
#[doc(hidden)]
pub trait ExportTree<T> {
    /// The number of the last export of type `T`, or `0` if none.
    const LAST: usize;
    /// Whether an export is of type `T`.
    const ANY: bool;
}

impl<T, V, const N: usize> ExportTree<T> for Leaf<V, N> {
    const LAST: usize = if same::<T, V>() { N } else { 0 };
    const ANY: bool = same::<T, V>();
}

impl<T, L: ExportTree<T>, R: ExportTree<T>> ExportTree<T> for Node<L, R> {
    const LAST: usize = last_export(L::LAST, R::LAST);
    const ANY: bool = L::ANY | R::ANY;
}

/// For internal purposes only. Should not be used.
/// An [`ExportTree`] without exports.
#[doc(hidden)]
pub struct Empty;

impl<T> ExportTree<T> for Empty {
    const LAST: usize = 0;
    const ANY: bool = false;
}

/// For internal purposes only. Should not be used.
/// The imported module number `N` (from 1) of a provider, whose exports are the tree `E`, in the
/// provider's [`ExportTree`] of modules: [`ExportTree::LAST`] is `N` if one of its exports is of
/// type `T`.
#[doc(hidden)]
pub struct ModuleLeaf<E, const N: usize>(PhantomData<fn() -> E>);

impl<T, E: ExportTree<T>, const N: usize> ExportTree<T> for ModuleLeaf<E, N> {
    const LAST: usize = if E::ANY { N } else { 0 };
    const ANY: bool = E::ANY;
}

/// For internal purposes only. Should not be used.
/// The exports (`#[export]` on the struct) of a module imported by the provider `P`: an
/// [`ExportTree`] of [`Leaf`]s whose number is the export's index in [`crate::RefInjectable`] and
/// [`crate::RefIterable`] (from 1), or [`Empty`]. Implemented by `#[module]`: a provider gets the
/// exports of its modules through it, without the modules' macros.
#[doc(hidden)]
pub trait ModuleExports<'prov, P> {
    /// The tree of exports.
    type Tree;
}

/// For internal purposes only. Should not be used.
/// The families ([`crate::ModuleFamily`]) of the modules imported by a provider: an
/// [`ExportTree`] of [`Leaf`]s numbered like its [`ImportAt`] impls. Implemented by `#[provider]`.
#[doc(hidden)]
pub trait Imports {
    /// The tree of families.
    type Families;
}

/// For internal purposes only. Should not be used.
/// The imported module number `N` (from 1) of a provider. Implemented by `#[provider]`.
#[doc(hidden)]
pub trait ImportAt<const N: usize> {
    /// The module.
    type Module;
    /// The provider's module.
    fn reference(&self) -> &Self::Module;
}

/// A provider's module of the family `F`: the last one it imports. One impl for every provider,
/// rather than one per imported module: impls keyed by the family of a module defined in another
/// crate (`ImportFamily<<Module as ModuleFamily>::Family>`) would conflict.
impl<P, F> crate::ImportFamily<F> for P
where
    P: Imports,
    <P as Imports>::Families: ExportTree<F>,
    P: ImportAt<{ gca!(LAST::<F, <P as Imports>::Families>) }>,
{
    type Module = <P as ImportAt<{ gca!(LAST::<F, <P as Imports>::Families>) }>>::Module;

    #[inline]
    fn reference(&self) -> &Self::Module {
        <P as ImportAt<{ gca!(LAST::<F, <P as Imports>::Families>) }>>::reference(self)
    }
}

/// For internal purposes only. Should not be used.
/// The value of the last export of type `T` of a module imported by `P`.
#[doc(hidden)]
pub trait ModuleProvide<'prov, T, P> {
    /// The value.
    fn module_provide(&'prov self, provider: &'prov P) -> T;
}

impl<'prov, M, P, T> ModuleProvide<'prov, T, P> for M
where
    M: ModuleExports<'prov, P>,
    <M as ModuleExports<'prov, P>>::Tree: ExportTree<T>,
    M: RefInjectable<'prov, { gca!(LAST::<T, <M as ModuleExports<'prov, P>>::Tree>) }, T, P>,
{
    #[inline]
    fn module_provide(&'prov self, provider: &'prov P) -> T {
        <M as RefInjectable<
            'prov,
            { gca!(LAST::<T, <M as ModuleExports<'prov, P>>::Tree>) },
            T,
            P,
        >>::inject(self, provider)
    }
}

/// For internal purposes only. Should not be used.
/// The values of type `T` among the exports of a module `M` imported by `P`, implemented by the
/// module's [`ModuleExports::Tree`]: each [`Leaf`] compares its type with `T` ([`SAME`]) and
/// selects an [`IterateIf`] impl.
#[doc(hidden)]
pub trait IterateTree<'prov, T, M, P> {
    /// The number of values of type `T`.
    const COUNT: usize;
    /// The value at `index` (`index < COUNT`).
    fn nth(module: &'prov M, provider: &'prov P, index: usize) -> Option<T>;
}

impl<'prov, T, M, P> IterateTree<'prov, T, M, P> for Empty {
    const COUNT: usize = 0;

    #[inline]
    fn nth(_: &'prov M, _: &'prov P, _: usize) -> Option<T> {
        None
    }
}

impl<'prov, T, M, P, V, const N: usize> IterateTree<'prov, T, M, P> for Leaf<V, N>
where
    Bool<{ gca!(SAME::<T, V>) }>: IterateIf<'prov, M, N, V, P, T>,
{
    const COUNT: usize = same::<T, V>() as usize;

    #[inline]
    fn nth(module: &'prov M, provider: &'prov P, index: usize) -> Option<T> {
        <Bool<{ gca!(SAME::<T, V>) }> as IterateIf<'prov, M, N, V, P, T>>::nth(
            module, provider, index,
        )
    }
}

impl<'prov, T, M, P, L, R> IterateTree<'prov, T, M, P> for Node<L, R>
where
    L: IterateTree<'prov, T, M, P>,
    R: IterateTree<'prov, T, M, P>,
{
    const COUNT: usize = L::COUNT + R::COUNT;

    #[inline]
    fn nth(module: &'prov M, provider: &'prov P, index: usize) -> Option<T> {
        if index < L::COUNT {
            L::nth(module, provider, index)
        } else {
            R::nth(module, provider, index - L::COUNT)
        }
    }
}

/// For internal purposes only. Should not be used.
/// [`ExportTree::LAST`], as a const item usable in bounds with `gca!`.
#[doc(hidden)]
pub const LAST<T, E: ExportTree<T>>: usize = E::LAST;

/// For internal purposes only. Should not be used.
/// [`ExportTree::ANY`], as a const item usable in bounds with `gca!`.
#[doc(hidden)]
pub const ANY<T, E: ExportTree<T>>: bool = E::ANY;

/// For internal purposes only. Should not be used.
/// A const bool as a type, to select impls with a compile-time comparison.
#[doc(hidden)]
pub struct Bool<const B: bool>;

/// For internal purposes only. Should not be used.
/// Creates the `index`-th value of the `N`-th group of exports of the module `M`, if the group's
/// type `V` is `T` (`Bool<true>`).
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{V}` is exported with other lifetimes than `{T}`",
    label = "the exports of a type must use the same lifetimes in every module",
    note = "`'prov` can be `'static`, but `&'static Config` and `&'prov Config` are different types"
)]
pub trait IterateIf<'prov, M, const N: usize, V, P, T> {
    /// The value, or `None` if the group isn't iterated.
    fn nth(module: &'prov M, provider: &'prov P, index: usize) -> Option<T>;
}

impl<'prov, M, const N: usize, V, P> IterateIf<'prov, M, N, V, P, V> for Bool<true>
where
    M: RefIterable<'prov, N, V, P>,
{
    #[inline]
    fn nth(module: &'prov M, provider: &'prov P, index: usize) -> Option<V> {
        Some(<M as RefIterable<'prov, N, V, P>>::inject(
            module, provider, index,
        ))
    }
}

impl<'prov, M, const N: usize, V, P, T> IterateIf<'prov, M, N, V, P, T> for Bool<false> {
    #[inline]
    fn nth(_: &'prov M, _: &'prov P, _: usize) -> Option<T> {
        None
    }
}

/// For internal purposes only. Should not be used.
/// The values of type `T` of the export number `N` (from 1) of a provider's imported modules:
/// `COUNT` values if the export's type is `T`, none otherwise. Implemented by `#[provider]`, one
/// impl per export: the provider's `Iterable` impl only needs one bound per export, whose `N` is a
/// literal, rather than one bound per export comparing types, which makes the compile time grow
/// much faster with the number of exports.
#[doc(hidden)]
pub trait IterateAt<'prov, T, const N: usize> {
    /// The number of values of type `T`.
    const COUNT: usize;
    /// The value at `index` (`index < COUNT`).
    fn nth_at(&'prov self, index: usize) -> Option<T>;
}

/// For internal purposes only. Should not be used.
/// Implemented when at least one module imported by the provider `P` exports the iterated type
/// `T`. Its messages are the ones of `Iterable` without the `type-id-iteration` feature.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{P}` cannot iterate over `{T}`",
    label = "no module imported by `{P}` exports `{T}`",
    note = "iteration covers the types exported with `#[export(...)]` on the struct of the modules imported by `{P}`"
)]
pub trait Exported<P, T> {}

impl<P, T> Exported<P, T> for Bool<true> {}

/// For internal purposes only. Should not be used.
/// Provides `T` from the export number `N` (from 1) of a provider's imported modules, or as an
/// injectable for `0` (no module exports `T`). Implemented by `#[provider]`.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot provide `{T}`",
    label = "`{T}` is not provided by `{Self}`",
    note = "`{Self}` can provide types marked `#[injectable]`, types given by its `#[provide]` attributes, and types exported (`#[export]`) by the modules it imports"
)]
pub trait ProvideAt<'prov, T, const N: usize> {
    /// The value.
    fn provide_at(&'prov self) -> T;
}

/// For internal purposes only. Should not be used.
/// Provides `T` from the `#[provide]` number `N` (from 1) of a provider, or for `0` (no
/// `#[provide]` gives `T`) from the exports of its imported modules or as an injectable.
/// Implemented by `#[provider]` (`N > 0`) and its imports (`0`): its `Provider` impl selects the
/// last `#[provide]` of type `T` with [`LAST`].
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot provide `{T}`",
    label = "`{T}` is not provided by `{Self}`",
    note = "`{Self}` can provide types marked `#[injectable]`, types given by its `#[provide]` attributes, and types exported (`#[export]`) by the modules it imports"
)]
pub trait ProvideAttr<'prov, T, const N: usize> {
    /// The value.
    fn provide_attr(&'prov self) -> T;
}

/// A provider as a `dyn Provider` of the types it provides. Without `type-id-iteration`, each
/// provider implements it: here, it would overlap with the provider's impl for every type.
impl<'prov, P, T> Injectable<'prov, P> for &'prov dyn Provider<'prov, T>
where
    P: Provider<'prov, T>,
{
    #[inline]
    fn inject(provider: &'prov P) -> Self {
        provider
    }
}
