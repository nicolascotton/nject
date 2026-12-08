//! The sources given to the temporary providers creating the fields of a struct (see
//! `crate::resolve`).
//! A shared reference given with a lifetime of a provider or of a module (ex: `#[provide] config:
//! &'a Config`, or `#[export(&'a Dep, self.0)]`), a "long" reference, can be requested for as long
//! as that lifetime, even beyond the provider borrow. So it can't be requested through a bound for
//! every borrow (`for<'p>`) unless that lifetime is `'static`, and the dependencies of the fields
//! of a struct are requested through such bounds, for every borrow of their temporary provider. To
//! them, a long reference is given for the provider borrow instead, which `&'prov self` implies
//! that lifetime outlives: with `ProvideAtBorrow` and `RefInjectableBorrow`, rather than
//! `ProvideAt` and `RefInjectable`. A request as written gets it as written (see
//! `crate::resolve::Written`): the fields themselves, and the types written with `'static` (ex: a
//! factory input `&'static Config`). A factory input naming the borrow (ex: `&Config`) gets it for
//! the borrow from any provider, which a bound for every borrow then accepts.

use crate::__private::{AsModule, RefInjectable};
use crate::type_selection::{
    At, Bool, ExportTree, IterateExports, IterateTree, Leaf, LeafIs, MODULE_LAST, ModuleExports,
    OfBorrow, same,
};
use core::marker::{PhantomData, gca};

/// A long reference (see the module docs) given by a `#[provide]` or a module export: a `Leaf`
/// whose selection gives it with `ProvideAtBorrow` or `RefInjectableBorrow` on the paths of the
/// temporary providers (see `ExportTree::BORROW`).
pub struct LongLeaf<F, const N: usize>(PhantomData<fn() -> F>);

impl<T, C, F: OfBorrow<C>, const N: usize> ExportTree<T, C> for LongLeaf<F, N> {
    const LAST: usize = if same::<T, F::Value>() { N } else { 0 };
    const BORROW: bool = true;
}

/// Iterated by the provider itself: for as long as the reference's lifetime, as a `Leaf`.
impl<'prov, T, P, F, const N: usize> IterateTree<'prov, T, P> for LongLeaf<F, N>
where
    Leaf<F, N>: IterateTree<'prov, T, P>,
{
    const COUNT: usize = <Leaf<F, N> as IterateTree<'prov, T, P>>::COUNT;

    #[inline]
    fn nth(provider: &'prov P, index: usize) -> Option<T> {
        <Leaf<F, N> as IterateTree<'prov, T, P>>::nth(provider, index)
    }
}

impl<'prov, T, M, P, F, const N: usize> IterateExports<'prov, T, M, P> for LongLeaf<F, N>
where
    Leaf<F, N>: IterateExports<'prov, T, M, P>,
{
    const COUNT: usize = <Leaf<F, N> as IterateExports<'prov, T, M, P>>::COUNT;

    #[inline]
    fn nth(module: &'prov M, provider: &'prov P, index: usize) -> Option<T> {
        <Leaf<F, N> as IterateExports<'prov, T, M, P>>::nth(module, provider, index)
    }
}

/// A `#[provide]` giving a long reference, for the borrow of the provider.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot provide `{T}`",
    label = "`{T}` is not provided by `{Self}`",
    note = "`{Self}` can provide types marked `#[injectable]`, types given by its `#[provide]` attributes, and types exported (`#[export]`) by the modules it imports"
)]
pub trait ProvideAtBorrow<'prov, T, Key> {
    /// Constructs the selected value.
    fn provide_at_borrow(&'prov self) -> T;
}

/// A module export of a long reference, for the borrow of the provider (see `RefInjectable`).
#[doc(hidden)]
pub trait RefInjectableBorrow<'prov, Key, Value, Provider> {
    fn inject_borrow(&'prov self, provider: &'prov Provider) -> Value;
}

/// The selected export of a module, for the borrow of the provider if it's a long reference.
#[doc(hidden)]
pub trait ModuleProvideShort<'prov, T, P> {
    /// Constructs the selected module export.
    fn module_provide_short(&'prov self, provider: &'prov P) -> T;
}

const MODULE_BORROW<T, C, M: ModuleExports<T, C>>: bool = M::BORROW;

/// `(At<N>, Bool<long>)` for the last export of `T` of a module.
#[doc(hidden)]
pub trait ModuleKeyShort<T, C> {
    /// The key of the export.
    type Key;
}

impl<T, C, M: ModuleExports<T, C>> ModuleKeyShort<T, C> for M {
    type Key = (
        At<{ gca!(MODULE_LAST::<T, C, M>) }>,
        Bool<{ gca!(MODULE_BORROW::<T, C, M>) }>,
    );
}

impl<'prov, M, P, T> ModuleProvideShort<'prov, T, P> for M
where
    M: ModuleKeyShort<T, &'prov ()>
        + RefShort<'prov, <M as ModuleKeyShort<T, &'prov ()>>::Key, T, P>,
{
    #[inline]
    fn module_provide_short(&'prov self, provider: &'prov P) -> T {
        <M as RefShort<'prov, <M as ModuleKeyShort<T, &'prov ()>>::Key, T, P>>::ref_short(
            self, provider,
        )
    }
}

/// The export of `ModuleKeyShort`: `RefInjectable`, or `RefInjectableBorrow` for a long reference.
#[doc(hidden)]
pub trait RefShort<'prov, Key, T, P> {
    fn ref_short(&'prov self, provider: &'prov P) -> T;
}

impl<'prov, M: RefInjectable<'prov, At<N>, T, P>, T, P, const N: usize>
    RefShort<'prov, (At<N>, Bool<false>), T, P> for M
{
    #[inline(always)]
    fn ref_short(&'prov self, provider: &'prov P) -> T {
        self.inject(provider)
    }
}

impl<'prov, M: RefInjectableBorrow<'prov, At<N>, T, P>, T, P, const N: usize>
    RefShort<'prov, (At<N>, Bool<true>), T, P> for M
{
    #[inline(always)]
    fn ref_short(&'prov self, provider: &'prov P) -> T {
        self.inject_borrow(provider)
    }
}

/// A long reference in the tree that a provider iterates for a temporary provider (`IterateAll`),
/// or in the tree of a module's exports iterated by one (`IterateModuleShort`): for the borrow.
pub struct ShortLeaf<F, const N: usize>(PhantomData<fn() -> F>);

impl<'prov, T, P, F: OfBorrow<&'prov ()>, const N: usize> IterateTree<'prov, T, P>
    for ShortLeaf<F, N>
where
    <F as LeafIs<T, &'prov ()>>::Found: ProvideShortIf<'prov, N, P, T>,
{
    const COUNT: usize = same::<T, F::Value>() as usize;

    #[inline]
    fn nth(provider: &'prov P, _: usize) -> Option<T> {
        <<F as LeafIs<T, &'prov ()>>::Found as ProvideShortIf<'prov, N, P, T>>::get(provider)
    }
}

/// Only a matching `#[provide]` requires its factory.
#[doc(hidden)]
pub trait ProvideShortIf<'prov, const N: usize, P, T> {
    fn get(provider: &'prov P) -> Option<T>;
}

impl<'prov, P: ProvideAtBorrow<'prov, T, At<N>>, const N: usize, T> ProvideShortIf<'prov, N, P, T>
    for Bool<true>
{
    #[inline]
    fn get(provider: &'prov P) -> Option<T> {
        Some(provider.provide_at_borrow())
    }
}

impl<'prov, const N: usize, P, T> ProvideShortIf<'prov, N, P, T> for Bool<false> {
    #[inline]
    fn get(_: &'prov P) -> Option<T> {
        None
    }
}

impl<'prov, T, M, P, F: OfBorrow<&'prov ()>, const N: usize> IterateExports<'prov, T, M, P>
    for ShortLeaf<F, N>
where
    <F as LeafIs<T, &'prov ()>>::Found: RefShortIf<'prov, M, N, P, T>,
{
    const COUNT: usize = same::<T, F::Value>() as usize;

    #[inline]
    fn nth(module: &'prov M, provider: &'prov P, _: usize) -> Option<T> {
        <<F as LeafIs<T, &'prov ()>>::Found as RefShortIf<'prov, M, N, P, T>>::get(module, provider)
    }
}

/// Only a matching export requires its factory.
#[doc(hidden)]
pub trait RefShortIf<'prov, M, const N: usize, P, T> {
    fn get(module: &'prov M, provider: &'prov P) -> Option<T>;
}

impl<'prov, M: RefInjectableBorrow<'prov, At<N>, T, P>, const N: usize, P, T>
    RefShortIf<'prov, M, N, P, T> for Bool<true>
{
    #[inline]
    fn get(module: &'prov M, provider: &'prov P) -> Option<T> {
        Some(module.inject_borrow(provider))
    }
}

impl<'prov, M, const N: usize, P, T> RefShortIf<'prov, M, N, P, T> for Bool<false> {
    #[inline]
    fn get(_: &'prov M, _: &'prov P) -> Option<T> {
        None
    }
}

/// A module's exports of `T` iterated for a temporary provider: its long references for the
/// borrow. Its private tree is used only in its generated impl.
#[doc(hidden)]
pub trait IterateModuleShort<'prov, T, P> {
    /// Number of matching exports.
    const COUNT: usize;
    /// Constructs the export at `index`, where `index < COUNT`.
    fn nth_short(&'prov self, provider: &'prov P, index: usize) -> Option<T>;
}

/// The exports of the imported module at field index `Key` iterated for a temporary provider (see
/// `ImportAt`).
#[doc(hidden)]
pub trait ImportAtShort<'prov, Key, T> {
    /// Constructs the export of type `T` at `index`, where `index` is less than the module's count.
    fn nth_export_short(&'prov self, index: usize) -> Option<T>;
}

/// An imported module in the tree that a provider iterates for a temporary provider, and in the
/// tree of a temporary provider's own imports: selected as a `ModuleLeaf`, iterated with
/// `ImportAtShort`.
pub struct ShortModuleLeaf<M, const N: usize>(PhantomData<fn() -> M>);

impl<'prov, T, M: AsModule, const N: usize> ExportTree<T, &'prov ()> for ShortModuleLeaf<M, N>
where
    M::Module: ModuleExports<T, &'prov ()>,
{
    const LAST: usize = if M::Module::LAST != 0 { N } else { 0 };
    const BORROW: bool = true;
    const FIXED_LAST: usize = if M::Module::FIXED_LAST != 0 { N } else { 0 };
}

impl<'prov, T, P: ImportAtShort<'prov, At<N>, T>, M: AsModule<P>, const N: usize>
    IterateTree<'prov, T, P> for ShortModuleLeaf<M, N>
where
    M::Module: IterateModuleShort<'prov, T, P>,
{
    const COUNT: usize = <M::Module as IterateModuleShort<'prov, T, P>>::COUNT;

    #[inline]
    fn nth(provider: &'prov P, index: usize) -> Option<T> {
        provider.nth_export_short(index)
    }
}
