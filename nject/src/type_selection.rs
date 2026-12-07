//! Compile-time selection. The macros use balanced trees in impl bounds and constant bodies,
//! never as public associated types: the leaves can name private dependencies and imports.
//! Only nject uses generic const arguments, and `gca!` calls take only type parameters (hiding
//! lifetimes behind a context type `C`) so `rustdoc` can evaluate impls in downstream crates.
//! The context carries the provider borrow (`&'prov ()`), never the provider type: a generic
//! provider selects without bounds when its sources don't use its parameters.
//! Type identity finds candidates (ignoring lifetimes); the selected factory must actually
//! return the requested Rust type. No value is cast.
//!
//! The traits are hidden from the docs so that their impls on user types are too.

use crate::__private::{AsModule, RefInjectable};
use crate::{Injectable, Provider};
use core::marker::{PhantomData, gca};

// `type_info::of` is `TypeId::of` without its `'static` bound.
pub(crate) const fn same<A, B>() -> bool {
    core::mem::type_info::of::<A>() == core::mem::type_info::of::<B>()
}

/// A source numbered from 1 (`0` selects the injectable fallback).
pub struct At<const N: usize>;
/// A `#[provide]` or module export of type `V`.
pub struct Leaf<V, const N: usize>(PhantomData<fn() -> V>);
/// An imported module in declaration order.
pub struct ModuleLeaf<M, const N: usize>(PhantomData<fn() -> M>);
/// A balanced pair of source trees.
pub struct Node<L, R>(PhantomData<(L, R)>);
/// No sources.
pub struct Empty;

/// Last source of type `T`. Context `C` is `()` for a module's exports, `&'prov ()` for a
/// provider's sources, and `Modules` for finding an imported module.
#[doc(hidden)]
pub trait ExportTree<T, C> {
    /// Last matching source number, or zero.
    const LAST: usize;
}

impl<T, C> ExportTree<T, C> for Empty {
    const LAST: usize = 0;
}

impl<T, C, V, const N: usize> ExportTree<T, C> for Leaf<V, N> {
    const LAST: usize = if same::<T, V>() { N } else { 0 };
}

impl<T, C, L: ExportTree<T, C>, R: ExportTree<T, C>> ExportTree<T, C> for Node<L, R> {
    const LAST: usize = if R::LAST != 0 { R::LAST } else { L::LAST };
}

/// Exports of a module, on its struct then its fields. Only the index, not the type of the export,
/// escapes the impl. `C` is `&'prov ()`: export types can name the provider borrow `'prov`.
#[doc(hidden)]
pub trait ModuleExports<T, C> {
    /// Last matching export number, in the order they are written, or zero.
    const LAST: usize;
}

impl<'prov, T, M: AsModule, const N: usize> ExportTree<T, &'prov ()> for ModuleLeaf<M, N>
where
    M::Module: ModuleExports<T, &'prov ()>,
{
    const LAST: usize = if M::Module::LAST != 0 { N } else { 0 };
}

const LAST<T, C, E: ExportTree<T, C>>: usize = E::LAST;
const ANY<T, C, E: ExportTree<T, C>>: bool = E::LAST != 0;

/// A type key so a provider can delegate directly to `ProvideAt` without a `gca!` in user code.
#[doc(hidden)]
pub trait Select<T, C> {
    /// `At<N>` for the last matching source.
    type Key;
}

impl<T, C, E: ExportTree<T, C>> Select<T, C> for E {
    type Key = At<{ gca!(LAST::<T, C, E>) }>;
}

/// The selected `#[provide]`, imported module, or injectable. Implemented per provider.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot provide `{T}`",
    label = "`{T}` is not provided by `{Self}`",
    note = "`{Self}` can provide types marked `#[injectable]`, types given by its `#[provide]` attributes, and types exported (`#[export]`) by the modules it imports"
)]
pub trait ProvideAt<'prov, T, Key> {
    /// Constructs the selected value.
    fn provide_at(&'prov self) -> T;
}

/// The last matching export of a module, with its typed factory bounds.
#[doc(hidden)]
pub trait ModuleProvide<'prov, T, P> {
    /// Constructs the selected module export.
    fn module_provide(&'prov self, provider: &'prov P) -> T;
}

const MODULE_LAST<T, C, M: ModuleExports<T, C>>: usize = M::LAST;

/// A lifetime-free key projection for a module's exports.
#[doc(hidden)]
pub trait ModuleKey<T, C> {
    /// `At<N>` for the last matching export of `T`.
    type Key;
}

impl<T, C, M: ModuleExports<T, C>> ModuleKey<T, C> for M {
    type Key = At<{ gca!(MODULE_LAST::<T, C, M>) }>;
}

impl<'prov, M, P: 'prov, T> ModuleProvide<'prov, T, P> for M
where
    M: ModuleKey<T, &'prov ()> + RefInjectable<'prov, <M as ModuleKey<T, &'prov ()>>::Key, T, P>,
{
    #[inline]
    fn module_provide(&'prov self, provider: &'prov P) -> T {
        <M as RefInjectable<'prov, <M as ModuleKey<T, &'prov ()>>::Key, T, P>>::inject(
            self, provider,
        )
    }
}

/// Type-level bool for selecting a branch.
pub struct Bool<const B: bool>;

/// The imported module at field index `Key` (`At<N>`, numbered from 1).
/// `Module` is a type parameter rather than an associated type so private modules never leak
/// into a public provider's interface.
#[doc(hidden)]
pub trait ImportAt<Key, Module> {
    /// Reference to the imported module at `Key`.
    fn reference_at(&self) -> &Module;
}

/// Lookup context for the imported modules themselves (to find a module imported twice).
pub struct Modules;

impl<T, M: AsModule, const N: usize> ExportTree<T, Modules> for ModuleLeaf<M, N> {
    const LAST: usize = if same::<T, M::Module>() { N } else { 0 };
}

/// The modules of a tree are different types, whatever the paths, aliases or generic args naming
/// them. Checked where the macros can't compare them by name.
#[doc(hidden)]
pub trait DistinctImports {}

impl DistinctImports for Empty {}

impl<M, const N: usize> DistinctImports for ModuleLeaf<M, N> {}

impl<L: DistinctImports + ImportsDisjoint<R>, R: DistinctImports> DistinctImports for Node<L, R> {}

/// No module of `Self` is imported in `O`.
#[doc(hidden)]
pub trait ImportsDisjoint<O> {}

impl<O> ImportsDisjoint<O> for Empty {}

impl<M: AsModule, const N: usize, O: Imports<M::Module>> ImportsDisjoint<O> for ModuleLeaf<M, N> where
    O::Found: ImportedOnce<M::Module>
{
}

impl<L: ImportsDisjoint<O>, R: ImportsDisjoint<O>, O> ImportsDisjoint<O> for Node<L, R> {}

/// Whether a tree imports the module `X`. An associated type rather than a `gca!` in a bound: a
/// blanket impl's bounds are evaluated by `rustdoc` for every type it documents.
#[doc(hidden)]
pub trait Imports<X> {
    /// `Bool<true>` if a leaf imports `X`.
    type Found;
}

impl<X, O: ExportTree<X, Modules>> Imports<X> for O {
    type Found = Bool<{ gca!(ANY::<X, Modules, O>) }>;
}

#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "module `{M}` is imported more than once",
    label = "`{M}` is imported more than once",
    note = "a provider imports each module once, including in its scopes, whatever the paths, aliases or generic args naming it"
)]
pub trait ImportedOnce<M> {}

impl<M> ImportedOnce<M> for Bool<false> {}

/// In-order iteration over a module's exports (`C = (&M, &P)`) or a provider's imports and
/// `#[provide]`s (`C = &P`).
#[doc(hidden)]
pub trait IterateTree<T, C> {
    /// Number of matching values.
    const COUNT: usize;
    /// Constructs the value at `index`, where `index < COUNT`.
    fn nth(from: C, index: usize) -> Option<T>;
}

impl<T, C> IterateTree<T, C> for Empty {
    const COUNT: usize = 0;

    #[inline]
    fn nth(_: C, _: usize) -> Option<T> {
        None
    }
}

impl<T, C: Copy, L: IterateTree<T, C>, R: IterateTree<T, C>> IterateTree<T, C> for Node<L, R> {
    const COUNT: usize = L::COUNT + R::COUNT;

    #[inline]
    fn nth(from: C, index: usize) -> Option<T> {
        if index < L::COUNT {
            L::nth(from, index)
        } else {
            R::nth(from, index - L::COUNT)
        }
    }
}

const SAME<A, B>: bool = same::<A, B>();

impl<'prov, T, M, P, V, const N: usize> IterateTree<T, (&'prov M, &'prov P)> for Leaf<V, N>
where
    Bool<{ gca!(SAME::<T, V>) }>: IterateIf<'prov, M, N, P, T>,
{
    const COUNT: usize = same::<T, V>() as usize;

    #[inline]
    fn nth((module, provider): (&'prov M, &'prov P), _: usize) -> Option<T> {
        <Bool<{ gca!(SAME::<T, V>) }> as IterateIf<'prov, M, N, P, T>>::get(module, provider)
    }
}

/// Only matching leaves require a factory for the requested output type and lifetimes.
#[doc(hidden)]
pub trait IterateIf<'prov, M, const N: usize, P, T> {
    fn get(module: &'prov M, provider: &'prov P) -> Option<T>;
}

impl<'prov, M: RefInjectable<'prov, At<N>, T, P>, const N: usize, P, T> IterateIf<'prov, M, N, P, T>
    for Bool<true>
{
    #[inline]
    fn get(module: &'prov M, provider: &'prov P) -> Option<T> {
        Some(module.inject(provider))
    }
}

impl<'prov, M, const N: usize, P, T> IterateIf<'prov, M, N, P, T> for Bool<false> {
    #[inline]
    fn get(_: &'prov M, _: &'prov P) -> Option<T> {
        None
    }
}

/// A provider's `#[provide]` of type `V`, iterated with the exports of its modules.
impl<'prov, T, P, V, const N: usize> IterateTree<T, &'prov P> for Leaf<V, N>
where
    Bool<{ gca!(SAME::<T, V>) }>: ProvideIf<'prov, N, P, T>,
{
    const COUNT: usize = same::<T, V>() as usize;

    #[inline]
    fn nth(provider: &'prov P, _: usize) -> Option<T> {
        <Bool<{ gca!(SAME::<T, V>) }> as ProvideIf<'prov, N, P, T>>::get(provider)
    }
}

/// Only matching `#[provide]`s require a factory for the requested output type and lifetimes.
#[doc(hidden)]
pub trait ProvideIf<'prov, const N: usize, P, T> {
    fn get(provider: &'prov P) -> Option<T>;
}

impl<'prov, P: ProvideAt<'prov, T, At<N>>, const N: usize, T> ProvideIf<'prov, N, P, T>
    for Bool<true>
{
    #[inline]
    fn get(provider: &'prov P) -> Option<T> {
        Some(provider.provide_at())
    }
}

impl<'prov, const N: usize, P, T> ProvideIf<'prov, N, P, T> for Bool<false> {
    #[inline]
    fn get(_: &'prov P) -> Option<T> {
        None
    }
}

/// A module's exports of `T`. Its private tree is used only in its generated impl.
#[doc(hidden)]
pub trait IterateModule<'prov, T, P> {
    /// Number of matching exports.
    const COUNT: usize;
    /// Constructs the export at `index`, where `index < COUNT`.
    fn nth(&'prov self, provider: &'prov P, index: usize) -> Option<T>;
}

impl<'prov, T, P: ImportAt<At<N>, M::Module>, M: AsModule<P>, const N: usize>
    IterateTree<T, &'prov P> for ModuleLeaf<M, N>
where
    M::Module: IterateModule<'prov, T, P> + 'prov,
{
    const COUNT: usize = M::Module::COUNT;

    #[inline]
    fn nth(provider: &'prov P, index: usize) -> Option<T> {
        M::Module::nth(provider.reference_at(), provider, index)
    }
}

/// At least one `#[provide]` or imported module must give the requested type.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{P}` cannot iterate over `{T}`",
    label = "`{T}` is not given by a `#[provide]` of `{P}` or exported by the modules it imports",
    note = "iteration covers the types given by the `#[provide]` attributes of `{P}` and exported (`#[export]`) by the modules it imports"
)]
pub trait Exported<P, T> {}

impl<P, T> Exported<P, T> for Bool<true> {}

/// Lifetime-free projection testing whether a tree exports `T`.
#[doc(hidden)]
pub trait HasExport<T, C> {
    /// `Bool<true>` if at least one leaf exports `T`.
    type Found;
}

impl<T, C, E: ExportTree<T, C>> HasExport<T, C> for E {
    type Found = Bool<{ gca!(ANY::<T, C, E>) }>;
}

/// Iteration over the provider's sources (its imports, then its `#[provide]`s), with a compile
/// error when none gives the type.
#[doc(hidden)]
pub trait IterateSources<'prov, P, T> {
    /// Total number of matching sources.
    const LEN: usize;
    /// Constructs the value at `index`.
    fn nth_value(provider: &'prov P, index: usize) -> Option<T>;
}

impl<'prov, P: 'prov, T, E> IterateSources<'prov, P, T> for E
where
    E: HasExport<T, &'prov ()> + IterateTree<T, &'prov P>,
    <E as HasExport<T, &'prov ()>>::Found: Exported<P, T>,
{
    const LEN: usize = E::COUNT;

    #[inline]
    fn nth_value(provider: &'prov P, index: usize) -> Option<T> {
        E::nth(provider, index)
    }
}

impl<'prov, P: Provider<'prov, T>, T> Injectable<'prov, P> for &'prov dyn Provider<'prov, T> {
    #[inline]
    fn inject(provider: &'prov P) -> Self {
        provider
    }
}
