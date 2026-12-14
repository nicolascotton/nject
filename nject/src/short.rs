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
use crate::partial::Before;
use crate::type_selection::{
    At, Bool, ExportTree, IterateExports, IterateTree, Last, LastBelow, Leaf, MODULE_LAST,
    ModuleExports, OfBorrow, same,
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

const impl<T, C, F: OfBorrow<C>, const N: usize> LastBelow<T, C> for LongLeaf<F, N> {
    fn last_below(bound: usize) -> Last {
        match N < bound && same::<T, F::Value>() {
            true => Last {
                number: N,
                borrow: true,
                fixed: N,
            },
            false => Last::NONE,
        }
    }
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

impl<'prov, T, M, P, S, F, const N: usize> IterateExports<'prov, T, M, P, S> for LongLeaf<F, N>
where
    Leaf<F, N>: IterateExports<'prov, T, M, P, S>,
{
    const COUNT: usize = <Leaf<F, N> as IterateExports<'prov, T, M, P, S>>::COUNT;

    #[inline]
    fn nth(module: &'prov M, provider: &'prov P, index: usize) -> Option<T> {
        <Leaf<F, N> as IterateExports<'prov, T, M, P, S>>::nth(module, provider, index)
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
pub trait RefInjectableBorrow<'prov, Key, Value, Provider, S> {
    fn inject_borrow(&'prov self, provider: &'prov Provider) -> Value;
}

/// The selected export of a module, for the borrow of the provider if it's a long reference.
#[doc(hidden)]
pub trait ModuleProvideShort<'prov, T, P, S>: Sized {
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

impl<'prov, M, P, T, S> ModuleProvideShort<'prov, T, P, S> for M
where
    M: ModuleKeyShort<T, &'prov ()>
        + RefShort<'prov, <M as ModuleKeyShort<T, &'prov ()>>::Key, T, P, S>,
{
    #[inline]
    fn module_provide_short(&'prov self, provider: &'prov P) -> T {
        <M as RefShort<'prov, <M as ModuleKeyShort<T, &'prov ()>>::Key, T, P, S>>::ref_short(
            self, provider,
        )
    }
}

const MODULE_EAGER_LAST<T, C, M: ModuleExports<T, C>>: usize = M::EAGER_LAST;
const MODULE_EAGER_BORROW<T, C, M: ModuleExports<T, C>>: bool = M::EAGER_BORROW;

/// The keys of the last export of `T` of a module given while a struct is being created (see
/// `ModuleExports::EAGER_LAST`), for `RefShort`.
#[doc(hidden)]
pub trait ModuleKeyEager<T, C> {
    /// `(At<N>, Bool<long>)`: for the borrow if it's a long reference.
    type Short;
    /// `(At<N>, Bool<false>)`: as the module exports it.
    type Written;
}

impl<T, C, M: ModuleExports<T, C>> ModuleKeyEager<T, C> for M {
    type Short = (
        At<{ gca!(MODULE_EAGER_LAST::<T, C, M>) }>,
        Bool<{ gca!(MODULE_EAGER_BORROW::<T, C, M>) }>,
    );
    type Written = (At<{ gca!(MODULE_EAGER_LAST::<T, C, M>) }>, Bool<false>);
}

/// `ModuleProvide`, among the exports given while a struct is being created (see
/// `ModuleExports::EAGER_LAST`): to a temporary provider and `init!`.
#[doc(hidden)]
pub trait ModuleProvideEager<'prov, T, P, S = crate::resolve::InModule<Self>>: Sized {
    /// Constructs the selected module export.
    fn module_provide_eager(&'prov self, provider: &'prov P) -> T;
}

impl<'prov, M, P, T, S> ModuleProvideEager<'prov, T, P, S> for M
where
    M: ModuleKeyEager<T, &'prov ()>
        + RefShort<'prov, <M as ModuleKeyEager<T, &'prov ()>>::Written, T, P, S>,
{
    #[inline]
    fn module_provide_eager(&'prov self, provider: &'prov P) -> T {
        <M as RefShort<'prov, <M as ModuleKeyEager<T, &'prov ()>>::Written, T, P, S>>::ref_short(
            self, provider,
        )
    }
}

/// `ModuleProvideShort`, among the exports given while a struct is being created (see
/// `ModuleProvideEager`).
#[doc(hidden)]
pub trait ModuleProvideEagerShort<'prov, T, P, S = crate::resolve::InModule<Self>>: Sized {
    /// Constructs the selected module export.
    fn module_provide_eager_short(&'prov self, provider: &'prov P) -> T;
}

impl<'prov, M, P, T, S> ModuleProvideEagerShort<'prov, T, P, S> for M
where
    M: ModuleKeyEager<T, &'prov ()>
        + RefShort<'prov, <M as ModuleKeyEager<T, &'prov ()>>::Short, T, P, S>,
{
    #[inline]
    fn module_provide_eager_short(&'prov self, provider: &'prov P) -> T {
        <M as RefShort<'prov, <M as ModuleKeyEager<T, &'prov ()>>::Short, T, P, S>>::ref_short(
            self, provider,
        )
    }
}

/// The export of `ModuleKeyShort`: `RefInjectable`, or `RefInjectableBorrow` for a long reference.
#[doc(hidden)]
pub trait RefShort<'prov, Key, T, P, S> {
    fn ref_short(&'prov self, provider: &'prov P) -> T;
}

impl<'prov, M: RefInjectable<'prov, At<N>, T, P, S>, T, P, S, const N: usize>
    RefShort<'prov, (At<N>, Bool<false>), T, P, S> for M
{
    #[inline(always)]
    fn ref_short(&'prov self, provider: &'prov P) -> T {
        self.inject(provider)
    }
}

impl<'prov, M: RefInjectableBorrow<'prov, At<N>, T, P, S>, T, P, S, const N: usize>
    RefShort<'prov, (At<N>, Bool<true>), T, P, S> for M
{
    #[inline(always)]
    fn ref_short(&'prov self, provider: &'prov P) -> T {
        self.inject_borrow(provider)
    }
}

/// An imported module in the tree of a temporary provider's own imports: selected as a
/// `ModuleLeaf`, with its long exports for the borrow, among the exports given while its struct is
/// being created (see `ModuleExports::EAGER_LAST`).
pub struct ShortModuleLeaf<M, const N: usize>(PhantomData<fn() -> M>);

impl<'prov, T, M: AsModule, const N: usize> ExportTree<T, &'prov ()> for ShortModuleLeaf<M, N>
where
    M::Module: ModuleExports<T, &'prov ()>,
{
    const LAST: usize = if M::Module::EAGER_LAST != 0 { N } else { 0 };
    const BORROW: bool = true;
    const FIXED_LAST: usize = if M::Module::EAGER_FIXED_LAST != 0 {
        N
    } else {
        0
    };
}

const impl<'prov, T, M: AsModule, const N: usize> LastBelow<T, &'prov ()> for ShortModuleLeaf<M, N>
where
    M::Module: ModuleExports<T, &'prov ()>,
{
    fn last_below(bound: usize) -> Last {
        match N < bound && M::Module::EAGER_LAST != 0 {
            true => Last {
                number: N,
                borrow: true,
                fixed: if M::Module::EAGER_FIXED_LAST != 0 {
                    N
                } else {
                    0
                },
            },
            false => Last::NONE,
        }
    }
}

// In a temporary provider, a leaf is in the `Fields` of its own field, which decides whether it
// is before the field created (see `crate::partial::Fields`).
const impl<'prov, T, M: AsModule, const N: usize, K> LastBelow<T, Before<'prov, K>>
    for ShortModuleLeaf<M, N>
where
    M::Module: ModuleExports<T, &'prov ()>,
{
    fn last_below(bound: usize) -> Last {
        <Self as LastBelow<T, &'prov ()>>::last_below(bound)
    }
}
