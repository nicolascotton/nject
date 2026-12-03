//! Compile-time selection. The macros use balanced trees in impl bounds and constant bodies,
//! never as public associated types: the leaves can name private dependencies and imports.
//! Only nject uses generic const arguments. Type identity finds candidates (ignoring lifetimes);
//! the selected factory must actually return the requested Rust type. No value is cast.

use crate::{Import, Injectable, ModuleFamily, Provider, RefInjectable};
use core::marker::{PhantomData, gca};

// `type_info::of` is `TypeId::of` without its `'static` bound.
pub(crate) const fn same<A, B>() -> bool {
    core::mem::type_info::of::<A>() == core::mem::type_info::of::<B>()
}

/// A source numbered from 1 (`0` selects the injectable fallback).
pub struct At<const N: usize>;
/// A `#[provide]` or struct export of type `V`.
pub struct Leaf<V, const N: usize>(PhantomData<fn() -> V>);
/// An imported module in declaration order.
pub struct ModuleLeaf<M, const N: usize>(PhantomData<fn() -> M>);
/// A balanced pair of source trees.
pub struct Node<L, R>(PhantomData<(L, R)>);
/// No sources.
pub struct Empty;

/// Last source of type `T`. Context `C` is `()` for a module's exports, `&'prov P` for a
/// provider's sources, and `Families` when finding the last import of a module family.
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

/// Exports on a module struct. Only the index, not the type of the export, escapes the impl.
pub trait ModuleExports<'prov, T, P> {
    /// Last matching struct export number, or zero.
    const LAST: usize;
}

impl<'prov, T, P, M: ModuleFamily<P>, const N: usize> ExportTree<T, &'prov P> for ModuleLeaf<M, N>
where
    M::Module: ModuleExports<'prov, T, P>,
{
    const LAST: usize = if M::Module::LAST != 0 { N } else { 0 };
}

const LAST<T, C, E: ExportTree<T, C>>: usize = E::LAST;
const ANY<T, C, E: ExportTree<T, C>>: bool = E::LAST != 0;

/// A type key so a provider can delegate directly to `ProvideAt` without a `gca!` in user code.
pub trait Select<T, C> {
    /// `At<N>` for the last matching source.
    type Key;
}

impl<T, C, E: ExportTree<T, C>> Select<T, C> for E {
    type Key = At<{ gca!(LAST::<T, C, E>) }>;
}

/// The selected `#[provide]`, imported module, or injectable. Implemented per provider.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot provide `{T}`",
    label = "`{T}` is not provided by `{Self}`",
    note = "`{Self}` can provide types marked `#[injectable]`, types given by its `#[provide]` attributes, and types exported (`#[export]`) by the modules it imports"
)]
pub trait ProvideAt<'prov, T, Key> {
    /// Constructs the selected value.
    fn provide_at(&'prov self) -> T;
}

/// The last matching struct export of a module, with its typed factory bounds.
pub trait ModuleProvide<'prov, T, P> {
    /// Constructs the selected module export.
    fn module_provide(&'prov self, provider: &'prov P) -> T;
}

const MODULE_LAST<'prov, T, P, M: ModuleExports<'prov, T, P>>: usize = M::LAST;

impl<'prov, M, P, T> ModuleProvide<'prov, T, P> for M
where
    M: ModuleExports<'prov, T, P>
        + RefInjectable<'prov, { gca!(MODULE_LAST::<'prov, T, P, M>) }, T, P>,
{
    #[inline]
    fn module_provide(&'prov self, provider: &'prov P) -> T {
        <M as RefInjectable<'prov, { gca!(MODULE_LAST::<'prov, T, P, M>) }, T, P>>::inject(
            self, provider,
        )
    }
}

/// Type-level bool for selecting a branch.
pub struct Bool<const B: bool>;

/// Lookup context for the generic module families used by field exports.
pub struct Families;

impl<P, F, M: ModuleFamily<P>, const N: usize> ExportTree<(P, F), Families> for ModuleLeaf<M, N> {
    const LAST: usize = if same::<F, M::Family>() { N } else { 0 };
}

/// The last module of a family. Providers use this in a bound: their public interfaces need
/// not expose their list of modules. At a leaf, Rust checks the actual family type as well.
pub trait FindFamily<F> {
    /// Last imported member of `F`.
    type Module;
}

impl<P, F, M: ModuleFamily<P, Family = F>, const N: usize> FindFamily<(P, F)> for ModuleLeaf<M, N> {
    type Module = M::Module;
}

pub trait FamilyBranch<F, L, R> {
    type Module;
}

impl<F, L, R: FindFamily<F>> FamilyBranch<F, L, R> for Bool<true> {
    type Module = R::Module;
}

impl<F, L: FindFamily<F>, R> FamilyBranch<F, L, R> for Bool<false> {
    type Module = L::Module;
}

impl<F, L, R: ExportTree<F, Families>> FindFamily<F> for Node<L, R>
where
    Bool<{ gca!(ANY::<F, Families, R>) }>: FamilyBranch<F, L, R>,
{
    type Module = <Bool<{ gca!(ANY::<F, Families, R>) }> as FamilyBranch<F, L, R>>::Module;
}

/// In-order iteration over a module's exports (`C = (&M, &P)`) or a provider's imports (`C = &P`).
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
pub trait IterateIf<'prov, M, const N: usize, P, T> {
    fn get(module: &'prov M, provider: &'prov P) -> Option<T>;
}

impl<'prov, M: RefInjectable<'prov, N, T, P>, const N: usize, P, T> IterateIf<'prov, M, N, P, T>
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

/// A module's struct exports of `T`. Its private tree is used only in its generated impl.
pub trait IterateModule<'prov, T, P> {
    /// Number of matching exports.
    const COUNT: usize;
    /// Constructs the export at `index`, where `index < COUNT`.
    fn nth(&'prov self, provider: &'prov P, index: usize) -> Option<T>;
}

impl<'prov, T, P: Import<M::Module>, M: ModuleFamily<P>, const N: usize> IterateTree<T, &'prov P>
    for ModuleLeaf<M, N>
where
    M::Module: IterateModule<'prov, T, P> + 'prov,
{
    const COUNT: usize = M::Module::COUNT;

    #[inline]
    fn nth(provider: &'prov P, index: usize) -> Option<T> {
        M::Module::nth(provider.reference(), provider, index)
    }
}

/// At least one imported module must export the requested type.
#[diagnostic::on_unimplemented(
    message = "`{P}` cannot iterate over `{T}`",
    label = "no module imported by `{P}` exports `{T}`",
    note = "iteration covers the types exported with `#[export(...)]` on the struct of the modules imported by `{P}`"
)]
pub trait Exported<P, T> {}

impl<P, T> Exported<P, T> for Bool<true> {}

/// Iteration over the provider's module tree, with a compile error for missing exports.
pub trait IterateSources<'prov, P, T> {
    /// Total number of matching exports.
    const LEN: usize;
    /// Constructs the export at `index`.
    fn nth_export(provider: &'prov P, index: usize) -> Option<T>;
}

impl<'prov, P: 'prov, T, E> IterateSources<'prov, P, T> for E
where
    E: ExportTree<T, &'prov P> + IterateTree<T, &'prov P>,
    Bool<{ gca!(ANY::<T, &'prov P, E>) }>: Exported<P, T>,
{
    const LEN: usize = E::COUNT;

    #[inline]
    fn nth_export(provider: &'prov P, index: usize) -> Option<T> {
        E::nth(provider, index)
    }
}

impl<'prov, P: Provider<'prov, T>, T> Injectable<'prov, P> for &'prov dyn Provider<'prov, T> {
    #[inline]
    fn inject(provider: &'prov P) -> Self {
        provider
    }
}
