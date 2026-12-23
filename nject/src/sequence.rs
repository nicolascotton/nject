//! `All<T>` in an export of `T`: only the exports before this one are candidates.
//! Eliminate later slots at the type level. Filtering a completed iterator at runtime
//! would still require the factory being checked to implement its own dependency.

use crate::nested::{Active, Context, EagerVia, Phase};
use crate::resolve::{Dep, KeyFrom, Number, OuterKey, Previous};
use crate::short::ProvideAtBorrow;
use crate::traversal::{Flow, Traversal};
use crate::type_selection::{
    At, Bool, Empty, ExportTree, IterateExports, IterateTree, LeafIs, Less, ModuleLeaf, Node,
    OfBorrow, Test, same,
};
use crate::view::SelfInProvideBody;
use crate::{Iter, Iterable};
use core::marker::{PhantomData, gca};

#[doc(hidden)]
pub trait Include<E> {
    type Tree;
}
impl<E> Include<E> for Bool<false> {
    type Tree = Empty;
}
impl<E> Include<E> for Bool<true> {
    type Tree = E;
}

/// The import tree up to, but excluding, slot `N`.
#[doc(hidden)]
pub trait Truncate<const N: usize> {
    type Tree;
}
impl<const N: usize> Truncate<N> for Empty {
    type Tree = Empty;
}
impl<L: Truncate<N>, R: Truncate<N>, const N: usize> Truncate<N> for Node<L, R> {
    type Tree = Node<L::Tree, R::Tree>;
}
/// An import before a decorator, viewed through the caller's construction phase.
pub struct PriorImport<M, const K: usize>(PhantomData<fn() -> M>);
impl<M, const K: usize, const N: usize> Truncate<N> for PriorImport<M, K>
where
    Bool<{ gca!(<Less<K, N> as Test>::IS) }>: Include<Self>,
{
    type Tree = <Bool<{ gca!(<Less<K, N> as Test>::IS) }> as Include<Self>>::Tree;
}
impl<'p, T, P: Phase, M, const K: usize> IterateTree<'p, T, P> for PriorImport<M, K>
where
    Active<P, ModuleLeaf<M, K>, EagerImport<K>>: IterateTree<'p, T, P>,
{
    const COUNT: usize =
        <Active<P, ModuleLeaf<M, K>, EagerImport<K>> as IterateTree<'p, T, P>>::COUNT;
    #[inline(always)]
    fn nth(provider: &'p P, index: usize) -> Option<T> {
        <Active<P, ModuleLeaf<M, K>, EagerImport<K>> as IterateTree<'p, T, P>>::nth(provider, index)
    }
}

/// Iteration through an earlier field during construction can only visit eager sources.
pub struct EagerImport<const K: usize>;
impl<'p, T, P: EagerVia<'p, T, P, K>, const K: usize> IterateTree<'p, T, P> for EagerImport<K> {
    const COUNT: usize = P::COUNT;
    #[inline(always)]
    fn nth(provider: &'p P, index: usize) -> Option<T> {
        provider.eager_via(provider, index)
    }
}

/// A named wrapper keeps the tree (which can contain private types) in the bounds
/// of generated impls instead of exposing it as an associated type.
pub struct Prefix<E, const N: usize>(PhantomData<E>);
impl<'p, T, P, E: Truncate<N>, const N: usize> IterateTree<'p, T, P> for Prefix<E, N>
where
    E::Tree: IterateTree<'p, T, P>,
{
    const COUNT: usize = E::Tree::COUNT;
    #[inline(always)]
    fn nth(provider: &'p P, i: usize) -> Option<T> {
        E::Tree::nth(provider, i)
    }
}

#[doc(hidden)]
pub trait EarlierImports<'p, T, Q, const N: usize> {
    const COUNT: usize;
    fn earlier_import(requester: &'p Q, index: usize) -> Option<T>;
}

#[doc(hidden)]
pub trait Earlier<'p, T, S, const LOCAL_ONLY: bool = false> {
    const COUNT: usize;
    fn earlier(&'p self, index: usize) -> Option<T>;
}
impl<'p, P, F, T, const I: usize, const N: usize, const LOCAL: bool>
    Earlier<'p, T, Number<N>, LOCAL> for SelfInProvideBody<P, F, I>
where
    P: EarlierImports<'p, T, Self, N>,
{
    const COUNT: usize = P::COUNT;
    #[inline(always)]
    fn earlier(&'p self, index: usize) -> Option<T> {
        P::earlier_import(self, index)
    }
}
/// A composite creates a new layer. Consult its caller only if there is no earlier
/// local match. Using the lookup key also avoids checking shadowed factories.
pub type Preceding<T, const N: usize> = Previous<Dep<T>, fn(&()) -> T, Number<N>>;

// The key is (has preceding exports, creates a new layer). A leaf shares the
// surrounding layer with its siblings. Once it has a match it can still see
// earlier siblings, but must not include an outer fallback as well.
pub trait OuterPrefix<'p, T, P, S> {
    const COUNT: usize;
    fn outer(provider: &'p P, index: usize) -> Option<T>;
}
impl<'p, T, P, S> OuterPrefix<'p, T, P, S> for (Bool<true>, Bool<true>) {
    const COUNT: usize = 0;
    #[inline(always)]
    fn outer(_: &'p P, _: usize) -> Option<T> {
        None
    }
}
impl<'p, T, P: Earlier<'p, T, S>, S, Layer> OuterPrefix<'p, T, P, S> for (Bool<false>, Layer) {
    const COUNT: usize = P::COUNT;
    #[inline(always)]
    fn outer(provider: &'p P, index: usize) -> Option<T> {
        provider.earlier(index)
    }
}
impl<'p, T, P: Earlier<'p, T, S, true>, S> OuterPrefix<'p, T, P, S> for (Bool<true>, Bool<false>) {
    const COUNT: usize = P::COUNT;
    #[inline(always)]
    fn outer(provider: &'p P, index: usize) -> Option<T> {
        provider.earlier(index)
    }
}

type ParentKey<K> = (<K as OuterKey>::Gives, Bool<true>);
impl<'p, P: Phase, M, T, S, const N: usize> Earlier<'p, T, Number<N>> for Context<P, M, S>
where
    M: EarlierImports<'p, T, Self, N> + KeyFrom<Preceding<T, N>, (P::Ready, &'p ())>,
    M::K: OuterKey,
    ParentKey<M::K>: OuterPrefix<'p, T, P, S>,
{
    const COUNT: usize = M::COUNT + <ParentKey<M::K> as OuterPrefix<'p, T, P, S>>::COUNT;
    #[inline(always)]
    fn earlier(&'p self, index: usize) -> Option<T> {
        if M::COUNT != 0 {
            M::earlier_import(self, index)
        } else {
            <ParentKey<M::K> as OuterPrefix<'p, T, P, S>>::outer(&self.provider, index)
        }
    }
}
impl<'p, P, M, T, S, const N: usize> Earlier<'p, T, Number<N>, true> for Context<P, M, S>
where
    M: EarlierImports<'p, T, Self, N>,
{
    const COUNT: usize = M::COUNT;
    #[inline(always)]
    fn earlier(&'p self, index: usize) -> Option<T> {
        M::earlier_import(self, index)
    }
}

/// Whether `E` has a source of `T`.
#[doc(hidden)]
pub struct Present<T, C, E>(PhantomData<(T, C, E)>);
impl<T, C, E: ExportTree<T, C>> Test for Present<T, C, E> {
    const IS: bool = E::LAST != 0;
}
pub trait PrefixKey<T, C, const LAYER: bool> {
    type Key;
}
impl<T, C, E: ExportTree<T, C>, const LAYER: bool> PrefixKey<T, C, LAYER> for E {
    type Key = (Bool<{ gca!(<Present<T, C, E> as Test>::IS) }>, Bool<LAYER>);
}

/// Earlier sibling imports followed by preceding exports, with fallback selected
/// before checking any factories in the enclosing layer.
pub struct ExportPrefix<E, const LAYER: bool>(PhantomData<E>);
impl<'p, T, M, P, S, E, const LAYER: bool> IterateExports<'p, T, M, P, S> for ExportPrefix<E, LAYER>
where
    E: IterateExports<'p, T, M, P, S> + PrefixKey<T, &'p (), LAYER>,
    E::Key: OuterPrefix<'p, T, P, S>,
{
    const COUNT: usize = E::Key::COUNT + E::COUNT;
    #[inline(always)]
    fn nth(module: &'p M, provider: &'p P, index: usize) -> Option<T> {
        if index < E::Key::COUNT {
            E::Key::outer(provider, index)
        } else {
            E::nth(module, provider, index - E::Key::COUNT)
        }
    }
    #[inline(always)]
    fn fold<B: Flow, const REV: bool>(
        module: &'p M,
        provider: &'p P,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        let (outer, local) = range.split(E::Key::COUNT);
        let outer_values = |i| E::Key::outer(provider, i);
        if REV {
            let acc = E::fold(module, provider, local, init, f);
            outer.fold(acc, f, outer_values)
        } else {
            let acc = outer.fold(init, f, outer_values);
            E::fold(module, provider, local, acc, f)
        }
    }
}

/// Export-local values preceding a factory at `I`, including its module's children.
#[doc(hidden)]
pub trait EarlierExports<'p, T, P, S, const I: usize> {
    const COUNT: usize;
    fn earlier_export(&'p self, provider: &'p P, index: usize) -> Option<T>;
    fn fold_earlier<B: Flow, const REV: bool>(
        &'p self,
        provider: &'p P,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B;
}

/// A temporary provider has two independent cutoffs: the field being constructed
/// (`K`) and the position of the requesting decorator (`N`). Exclude unfilled slots
/// before checking their factories, just as for ordinary single-value requests.
pub struct Staged<E, const I: usize, const FROM: usize, const K: usize>(PhantomData<E>);
/// See `Staged`.
#[doc(hidden)]
pub struct Visible<const I: usize, const FROM: usize, const K: usize, const N: usize>;
impl<const I: usize, const FROM: usize, const K: usize, const N: usize> Test
    for Visible<I, FROM, K, N>
{
    const IS: bool = FROM <= K && I < N;
}
impl<E, const I: usize, const FROM: usize, const K: usize, const N: usize> Truncate<N>
    for Staged<E, I, FROM, K>
where
    Bool<{ gca!(<Visible<I, FROM, K, N> as Test>::IS) }>: Include<E>,
{
    type Tree = <Bool<{ gca!(<Visible<I, FROM, K, N> as Test>::IS) }> as Include<E>>::Tree;
}

/// Struct and field factories on a temporary provider lend their values for its borrow.
pub struct FieldValue<F, const I: usize>(PhantomData<fn() -> F>);
pub trait GetField<'p, T, P, const I: usize> {
    fn get(provider: &'p P) -> Option<T>;
}
impl<'p, T, P: ProvideAtBorrow<'p, T, At<I>>, const I: usize> GetField<'p, T, P, I> for Bool<true> {
    #[inline(always)]
    fn get(provider: &'p P) -> Option<T> {
        Some(provider.provide_at_borrow())
    }
}
impl<'p, T, P, const I: usize> GetField<'p, T, P, I> for Bool<false> {
    #[inline(always)]
    fn get(_: &'p P) -> Option<T> {
        None
    }
}
impl<'p, T, P, F: OfBorrow<&'p ()>, const I: usize> IterateTree<'p, T, P> for FieldValue<F, I>
where
    <F as LeafIs<T, &'p ()>>::Found: GetField<'p, T, P, I>,
{
    const COUNT: usize = same::<T, F::Value>() as usize;
    #[inline(always)]
    fn nth(provider: &'p P, _: usize) -> Option<T> {
        <<F as LeafIs<T, &'p ()>>::Found as GetField<'p, T, P, I>>::get(provider)
    }
}

/// Use the same local/outer decision as a single dependency during construction.
#[doc(hidden)]
pub trait StageValues<'p, T, P, O, Tree> {
    const COUNT: usize;
    fn nth(provider: &'p P, outer: &'p O, index: usize) -> Option<T>;
}
impl<'p, T, P, O, Tree: IterateTree<'p, T, P>, N, B, A> StageValues<'p, T, P, O, Tree>
    for (Bool<true>, N, B, A)
{
    const COUNT: usize = Tree::COUNT;
    #[inline(always)]
    fn nth(provider: &'p P, _: &'p O, index: usize) -> Option<T> {
        Tree::nth(provider, index)
    }
}
impl<'p, T, P, O: Iterable<'p, T>, Tree, N, B, A> StageValues<'p, T, P, O, Tree>
    for (Bool<false>, N, B, A)
{
    const COUNT: usize = O::LEN;
    #[inline(always)]
    fn nth(_: &'p P, outer: &'p O, index: usize) -> Option<T> {
        outer.nth_value(index)
    }
}

/// The value of an `All<T>` input: an `Iter` over `Source`, which may be the provider, the view
/// of a body, or the sources before the factory.
#[doc(hidden)]
pub trait Collection<'p, T, P, V, Limit = ()> {
    type Source: Iterable<'p, T>;
    fn collection(provider: &'p P, view: &'p V) -> Iter<'p, Self::Source, T>;
}
impl<'p, T, P: Iterable<'p, T>, V, Limit> Collection<'p, T, P, V, Limit> for Bool<false> {
    type Source = P;
    #[inline(always)]
    fn collection(provider: &'p P, _: &'p V) -> Iter<'p, P, T> {
        Iter::new(provider)
    }
}
impl<'p, T, P, V: Iterable<'p, T>> Collection<'p, T, P, V> for Bool<true> {
    type Source = V;
    #[inline(always)]
    fn collection(_: &'p P, view: &'p V) -> Iter<'p, V, T> {
        Iter::new(view)
    }
}
// While constructing fields, the temporary provider knows its initialized prefix.
impl<'p, T, P: Earlier<'p, T, Number<N>>, const N: usize> Collection<'p, T, P, P, Number<N>>
    for Bool<true>
{
    type Source = EarlierOf<P, N>;
    #[inline(always)]
    fn collection(provider: &'p P, _: &'p P) -> Iter<'p, EarlierOf<P, N>, T> {
        Iter::new(EarlierOf::of(provider))
    }
}

/// The sources of a temporary provider `P` before the value it creates at position `N`.
#[doc(hidden)]
#[repr(transparent)]
pub struct EarlierOf<P, const N: usize>(P);

impl<P, const N: usize> EarlierOf<P, N> {
    #[inline(always)]
    fn of(provider: &P) -> &Self {
        // SAFETY: `EarlierOf` is `repr(transparent)` over `P`, and the borrow is not extended.
        unsafe { &*(provider as *const P as *const Self) }
    }
}

impl<'p, T, P: Earlier<'p, T, Number<N>>, const N: usize> Iterable<'p, T> for EarlierOf<P, N> {
    type Iter
        = Iter<'p, Self, T>
    where
        Self: 'p;
    const LEN: usize = P::COUNT;
    #[inline]
    fn iter(&'p self) -> Self::Iter {
        Iter::new(self)
    }
    #[inline]
    fn nth_value(&'p self, index: usize) -> Option<T> {
        self.0.earlier(index)
    }
}

/// Select ordinary iteration or the prefix by Rust type identity (including aliases).
#[doc(hidden)]
pub trait Sequence<'p, T, M, P, S, Q, const I: usize> {
    const LEN: usize;
    fn nth(module: &'p M, provider: &'p P, requester: &'p Q, index: usize) -> Option<T>;
    fn fold<B: Flow, const REV: bool>(
        module: &'p M,
        provider: &'p P,
        requester: &'p Q,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B;
}
impl<'p, T, M, P, S, Q: Iterable<'p, T>, const I: usize> Sequence<'p, T, M, P, S, Q, I>
    for Bool<false>
{
    const LEN: usize = Q::LEN;
    #[inline(always)]
    fn nth(_: &'p M, _: &'p P, requester: &'p Q, index: usize) -> Option<T> {
        requester.nth_value(index)
    }
    #[inline(always)]
    fn fold<B: Flow, const REV: bool>(
        _: &'p M,
        _: &'p P,
        requester: &'p Q,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        requester.fold_values(range, init, f)
    }
}
impl<'p, T, M, P, S, Q, const I: usize> Sequence<'p, T, M, P, S, Q, I> for Bool<true>
where
    M: EarlierExports<'p, T, P, S, I>,
{
    const LEN: usize = M::COUNT;
    #[inline(always)]
    fn nth(module: &'p M, provider: &'p P, _: &'p Q, index: usize) -> Option<T> {
        module.earlier_export(provider, index)
    }
    #[inline(always)]
    fn fold<B: Flow, const REV: bool>(
        module: &'p M,
        provider: &'p P,
        _: &'p Q,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        module.fold_earlier(provider, range, init, f)
    }
}

/// The sources of an `All<T>` input of the export at `I` of the module `M`, imported by `P` at
/// `S` and resolving through `Q`, selected by `K` (see `Sequence`). The export keeps it in a
/// local, and gives the input an `Iter` over it.
#[doc(hidden)]
pub struct ExportValues<'p, K, M, P, Q, S, const I: usize> {
    module: &'p M,
    provider: &'p P,
    requester: &'p Q,
    key: PhantomData<fn() -> (K, S)>,
}

impl<'p, K, M, P, Q, S, const I: usize> ExportValues<'p, K, M, P, Q, S, I> {
    #[inline(always)]
    pub fn new(module: &'p M, provider: &'p P, requester: &'p Q) -> Self {
        Self {
            module,
            provider,
            requester,
            key: PhantomData,
        }
    }
}

impl<'s, 'p: 's, T, K, M, P, Q, S, const I: usize> Iterable<'s, T>
    for ExportValues<'p, K, M, P, Q, S, I>
where
    K: Sequence<'p, T, M, P, S, Q, I>,
{
    type Iter
        = Iter<'s, Self, T>
    where
        Self: 's;
    const LEN: usize = K::LEN;
    #[inline]
    fn iter(&'s self) -> Self::Iter {
        Iter::new(self)
    }
    #[inline]
    fn nth_value(&'s self, index: usize) -> Option<T> {
        K::nth(self.module, self.provider, self.requester, index)
    }
    #[inline(always)]
    fn fold_values<B: Flow, const REV: bool>(
        &'s self,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        K::fold(self.module, self.provider, self.requester, range, init, f)
    }
}
