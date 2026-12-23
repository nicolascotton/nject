//! A `#[provide]` body using `self` (other than for the provider's fields) gets the provider as a
//! `SelfInProvideBody` at its position: requests resolve from it, rather than from the provider.
//! Arbitrary code isn't a bound that rustc follows from the requests, so a body calling itself back
//! would compile into unbounded recursion. From a view, a body gets, for the type it gives, the
//! sources before it (as a factory input, see `crate::resolve::Previous`). Typed calls are checked
//! as factory bounds, even when the other body is later. An opaque body forms an ordering boundary:
//! calls between bodies using `self` can cross it only backwards (see `Reach`). The view follows
//! requests through injectables and the factory inputs of the sources it selects (see
//! `ProvideVia`).
//!
//! Code reaching the provider through its own type (its methods, through `Deref`) resolves from the
//! provider: nject can't follow it.

use crate::lazy::OwnerOf;
use crate::partial::InScope;
use crate::resolve::{Dep, InView, KeyOf, Resolve, resolve};
use crate::short::{LongLeaf, ProvideAtBorrow};
use crate::traversal::{Flow, Traversal};
use crate::type_selection::{
    Bool, Empty, ImportAt, IterateTree, Leaf, Less, ModuleLeaf, Node, OfBorrow, ProvideAt,
    ProvideIf, Test, same,
};
use crate::{Iter, Iterable, Provider};
use core::fmt;
use core::marker::{PhantomData, gca};
use core::ops::Deref;

/// The provider (or scope) `P`, as `self` in the body of its `#[provide]` number `N`, which gives
/// `F` (a function of the borrow, see `OfBorrow`). See the module docs. Errors about a missing
/// dependency name it: it tells which provider misses it.
#[doc(hidden)]
#[repr(transparent)]
pub struct SelfInProvideBody<P, F, const N: usize> {
    // Private: a body's field accesses (ex: `(*self).0`) skip them for the provider's.
    own: PhantomData<fn() -> F>,
    provider: P,
}

impl<P, F, const N: usize> SelfInProvideBody<P, F, N> {
    /// The provider, as `self` in the body of its `#[provide]` number `N`.
    #[inline(always)]
    pub fn of(provider: &P) -> &Self {
        // SAFETY: `SelfInProvideBody` is `repr(transparent)` over `P`.
        unsafe { &*(provider as *const P as *const Self) }
    }

    /// Provides a value of the requested type, from the position of the body: see the provider's
    /// `provide` method.
    #[inline]
    pub fn provide<'p, T>(&'p self) -> T
    where
        Self: Provider<'p, T>,
    {
        <Self as Provider<'p, T>>::provide(self)
    }

    /// Iterates over the values of the requested type, from the position of the body: see the
    /// provider's `iter` method.
    #[inline]
    pub fn iter<'p, T>(&'p self) -> Iter<'p, Self, T>
    where
        Self: Iterable<'p, T>,
    {
        Iter::new(self)
    }

    /// The view, for its requests written in a body (`self.provide::<T>()`, `self.iter::<T>()`):
    /// see `Requests`.
    #[inline(always)]
    pub fn requests(&self) -> Requests<'_, Self> {
        Requests(self)
    }
}

// The provider's fields and methods.
impl<P, F, const N: usize> Deref for SelfInProvideBody<P, F, N> {
    type Target = P;

    #[inline(always)]
    fn deref(&self) -> &P {
        &self.provider
    }
}

/// A view `V` (see `SelfInProvideBody`), receiving the requests written in a body
/// (`self.provide::<T>()`, `self.iter::<T>()`). Unlike the view, it doesn't deref to the provider:
/// when a request fails to compile, rustc then doesn't suggest calling the provider's own method of
/// the same name instead, which would compile, skip the checks of the view, and could call the body
/// back at runtime.
#[doc(hidden)]
pub struct Requests<'p, V>(&'p V);

impl<'p, V> Requests<'p, V> {
    /// See the provider's `provide` method.
    #[inline(always)]
    pub fn provide<T>(self) -> T
    where
        V: Provider<'p, T>,
    {
        self.0.provide()
    }

    /// See the provider's `iter` method.
    #[inline(always)]
    pub fn iter<T>(self) -> Iter<'p, V, T>
    where
        V: Iterable<'p, T>,
    {
        Iter::new(self.0)
    }
}

// Formatting `self` formats the provider.
impl<P: fmt::Debug, F, const N: usize> fmt::Debug for SelfInProvideBody<P, F, N> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.provider.fmt(f)
    }
}

impl<P: fmt::Display, F, const N: usize> fmt::Display for SelfInProvideBody<P, F, N> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.provider.fmt(f)
    }
}

impl<'p, P, F, T, const N: usize> Provider<'p, T> for SelfInProvideBody<P, F, N>
where
    Self: KeyOf<Dep<T>, &'p ()>,
    T: Resolve<'p, Self, Dep<T>, <Self as KeyOf<Dep<T>, &'p ()>>::K>,
{
    #[inline]
    fn provide(&'p self) -> T {
        resolve::<Dep<T>, Self>(self)
    }
}

// The provider's selection, from the position of the body.
impl<R, C, P: KeyOf<InView<R, F, N>, C>, F, const N: usize> KeyOf<R, C>
    for SelfInProvideBody<P, F, N>
{
    type K = <P as KeyOf<InView<R, F, N>, C>>::K;
}

/// The source `K` (`At<N>`) of a provider giving `T`, requested from `Q`, a view of it (see
/// `SelfInProvideBody`): its factory inputs are resolved with `Q`, and a `#[provide]` whose body
/// uses `self` requires `Q` to come after its last opaque boundary (see `Reach`). Generated for
/// providers having such a body.
#[doc(hidden)]
pub trait ProvideVia<'p, T, K, Q> {
    fn provide_via(&'p self, requester: &'p Q) -> T;
}

/// `ProvideVia`, with a long reference for the borrow (see `crate::short`).
#[doc(hidden)]
pub trait ProvideViaBorrow<'p, T, K, Q> {
    fn provide_via_borrow(&'p self, requester: &'p Q) -> T;
}

/// `ImportAt`, requested from a view `Q` (see `ProvideVia`).
#[doc(hidden)]
pub trait ImportVia<'p, K, T, Q> {
    fn nth_export_via(&'p self, requester: &'p Q, index: usize) -> Option<T>;
    fn fold_export_via<B: Flow, const REV: bool>(
        &'p self,
        requester: &'p Q,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B;
}

/// Iteration over the values of `T` given by the sources of a provider, from its view `Q` at the
/// `#[provide]` number `N` giving `F`: for `F`, the sources before it (see `BelowOwn`).
#[doc(hidden)]
pub trait IterateVia<'p, T, Q, F, const N: usize> {
    const LEN: usize;
    fn nth_via(requester: &'p Q, index: usize) -> Option<T>;
    fn fold_via<B: Flow, const REV: bool>(
        requester: &'p Q,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B;
}

impl<'p, T, P: ProvideVia<'p, T, K, Self>, F, K, const N: usize> ProvideAt<'p, T, K>
    for SelfInProvideBody<P, F, N>
{
    #[inline(always)]
    fn provide_at(&'p self) -> T {
        self.provider.provide_via(self)
    }
}

impl<'p, T, P: ProvideViaBorrow<'p, T, K, Self>, F, K, const N: usize> ProvideAtBorrow<'p, T, K>
    for SelfInProvideBody<P, F, N>
{
    #[inline(always)]
    fn provide_at_borrow(&'p self) -> T {
        self.provider.provide_via_borrow(self)
    }
}

impl<'p, T, P: ImportVia<'p, K, T, Self>, F, K, const N: usize> ImportAt<'p, K, T>
    for SelfInProvideBody<P, F, N>
{
    #[inline(always)]
    fn nth_export(&'p self, index: usize) -> Option<T> {
        self.provider.nth_export_via(self, index)
    }
    #[inline(always)]
    fn fold_exports<B: Flow, const REV: bool>(
        &'p self,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        self.provider.fold_export_via(self, range, init, f)
    }
}

impl<'p, T, P: IterateVia<'p, T, Self, F, N>, F, const N: usize> Iterable<'p, T>
    for SelfInProvideBody<P, F, N>
{
    type Iter
        = Iter<'p, Self, T>
    where
        Self: 'p;

    #[inline]
    fn iter(&'p self) -> Self::Iter {
        Iter::new(self)
    }

    const LEN: usize = P::LEN;

    #[inline]
    fn nth_value(&'p self, index: usize) -> Option<T> {
        P::nth_via(self, index)
    }
    #[inline(always)]
    fn fold_values<B: Flow, const REV: bool>(
        &'p self,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        P::fold_via(self, range, init, f)
    }
}

// A module's `#[lazy]` exports resolve their factory inputs with the provider owning it, rather
// than the view requesting them: their value is shared.
impl<'p, M, P: OwnerOf<'p, M, N>, F, const N: usize> OwnerOf<'p, M> for SelfInProvideBody<P, F, N> {
    type Owner = P::Owner;

    #[inline(always)]
    fn owner(&'p self) -> &'p P::Owner {
        self.provider.owner()
    }
}

// A scope's body requesting the scope.
impl<'p, S, P: InScope<'p, S>, F, const N: usize> InScope<'p, S> for SelfInProvideBody<P, F, N> {
    #[inline]
    fn scope(&'p self) -> &'p S {
        self.provider.scope()
    }
}

/// Whether the requester (`Self`), a view at a `#[provide]` body, comes after the opaque
/// boundary `M`: true if `Before` implements `WrittenBefore`. The view
/// resolving `#[lazy]` factory inputs preserves this limit (see `crate::lazy::OwnerView`). An
/// associated type rather than a bound of the impl: rustc then reports the unmet requirement
/// itself.
#[doc(hidden)]
pub trait Reach<const M: usize> {
    /// `Bool<true>` if it can.
    type Before;
}

impl<P, F, const N: usize, const M: usize> Reach<M> for SelfInProvideBody<P, F, N> {
    type Before = Bool<{ gca!(<Less<M, N> as Test>::IS) }>;
}

#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "a request between factory bodies cannot cross an opaque `self` request forwards",
    label = "this request reaches or crosses an opaque factory at or after the caller",
    note = "use typed factory inputs or explicit `self.provide::<T>()` calls, or put the requested body first",
    note = "for the type it gives, a `#[provide]` gets the sources written before it"
)]
pub trait WrittenBefore {}

impl WrittenBefore for Bool<true> {}

/// The source tree `E` of a provider, iterated from a view at its `#[provide]` number `N` giving
/// `F` (see `IterateVia`): for `F`, the `#[provide]`s before it. The imported modules all come
/// before the `#[provide]`s.
#[doc(hidden)]
pub struct BelowOwn<E, F, const N: usize>(PhantomData<fn() -> (E, F)>);

impl<'p, T, P, F, const N: usize> IterateTree<'p, T, P> for BelowOwn<Empty, F, N> {
    const COUNT: usize = 0;

    #[inline]
    fn nth(_: &'p P, _: usize) -> Option<T> {
        None
    }
}

impl<'p, T, P, L, R, F, const N: usize> IterateTree<'p, T, P> for BelowOwn<Node<L, R>, F, N>
where
    BelowOwn<L, F, N>: IterateTree<'p, T, P>,
    BelowOwn<R, F, N>: IterateTree<'p, T, P>,
{
    const COUNT: usize = <BelowOwn<L, F, N> as IterateTree<'p, T, P>>::COUNT
        + <BelowOwn<R, F, N> as IterateTree<'p, T, P>>::COUNT;

    #[inline]
    fn nth(provider: &'p P, index: usize) -> Option<T> {
        let left = <BelowOwn<L, F, N> as IterateTree<'p, T, P>>::COUNT;
        if index < left {
            <BelowOwn<L, F, N> as IterateTree<'p, T, P>>::nth(provider, index)
        } else {
            <BelowOwn<R, F, N> as IterateTree<'p, T, P>>::nth(provider, index - left)
        }
    }
    #[inline(always)]
    fn fold<B: Flow, const REV: bool>(
        provider: &'p P,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        <Node<BelowOwn<L, F, N>, BelowOwn<R, F, N>> as IterateTree<'p, T, P>>::fold(
            provider, range, init, f,
        )
    }
}

impl<'p, T, P, M, F, const K: usize, const N: usize> IterateTree<'p, T, P>
    for BelowOwn<ModuleLeaf<M, K>, F, N>
where
    ModuleLeaf<M, K>: IterateTree<'p, T, P>,
{
    const COUNT: usize = <ModuleLeaf<M, K> as IterateTree<'p, T, P>>::COUNT;

    #[inline]
    fn nth(provider: &'p P, index: usize) -> Option<T> {
        <ModuleLeaf<M, K> as IterateTree<'p, T, P>>::nth(provider, index)
    }
    #[inline(always)]
    fn fold<B: Flow, const REV: bool>(
        provider: &'p P,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        <ModuleLeaf<M, K> as IterateTree<'p, T, P>>::fold(provider, range, init, f)
    }
}

/// Whether the `#[provide]` number `K`, giving `G` (see `OfBorrow`), is iterated over `T` from a view
/// at the `#[provide]` number `N`, giving `F`.
#[doc(hidden)]
pub struct Iterated<T, C, G, F, const K: usize, const N: usize>(PhantomData<(T, C, G, F)>);
impl<T, C, G: OfBorrow<C>, F: OfBorrow<C>, const K: usize, const N: usize> Test
    for Iterated<T, C, G, F, K, N>
{
    const IS: bool = same::<T, G::Value>() && (K < N || !same::<T, F::Value>());
}

impl<'p, T, P, G, F, const K: usize, const N: usize> IterateTree<'p, T, P>
    for BelowOwn<Leaf<G, K>, F, N>
where
    G: OfBorrow<&'p ()>,
    F: OfBorrow<&'p ()>,
    Bool<{ gca!(<Iterated<T, &'p (), G, F, K, N> as Test>::IS) }>: ProvideIf<'p, K, P, T>,
{
    const COUNT: usize =
        (same::<T, G::Value>() && (K < N || !same::<T, <F as OfBorrow<&'p ()>>::Value>())) as usize;

    #[inline]
    fn nth(provider: &'p P, _: usize) -> Option<T> {
        <Bool<{ gca!(<Iterated<T, &'p (), G, F, K, N> as Test>::IS) }> as ProvideIf<'p, K, P, T>>::get(provider)
    }
}

impl<'p, T, P, G, F, const K: usize, const N: usize> IterateTree<'p, T, P>
    for BelowOwn<LongLeaf<G, K>, F, N>
where
    BelowOwn<Leaf<G, K>, F, N>: IterateTree<'p, T, P>,
{
    const COUNT: usize = <BelowOwn<Leaf<G, K>, F, N> as IterateTree<'p, T, P>>::COUNT;

    #[inline]
    fn nth(provider: &'p P, index: usize) -> Option<T> {
        <BelowOwn<Leaf<G, K>, F, N> as IterateTree<'p, T, P>>::nth(provider, index)
    }
}
