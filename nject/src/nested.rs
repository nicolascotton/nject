//! A composite module's factories see all its children, but only explicitly re-exported
//! children enter the public export tree. A context is a view of the caller: the module
//! is reached by its import position, so no temporary pair of references is needed.

use crate::__private::AsModule;
use crate::lazy::OwnerOf;
use crate::partial::InScope;
use crate::resolve::{
    Dep, Inject, KeyFrom, KeyOf, NoBound, OuterKey, Own, Request, Resolve, resolve,
};
use crate::short::{ProvideAtBorrow, RefInjectableBorrow};
use crate::traversal::{Flow, Traversal};
use crate::type_selection::{
    At, Bool, ExportTree, ImportAt, IterateExports, IterateTree, ModuleExports, ModuleLeaf,
    ProvideAt,
};
use crate::view::{ImportVia, SelfInProvideBody};
use crate::{__private::RefInjectable, Iter, Iterable, Provider};
use core::marker::PhantomData;

/// Select the same sources at every nesting level. Only a finished owner can
/// initialize a cache; `init!` and temporary field providers use the eager tree.
#[doc(hidden)]
pub trait Phase {
    type Ready: ChooseTree;
}
#[doc(hidden)]
pub trait ChooseTree {
    type Tree<All, Eager>;
}
impl ChooseTree for Bool<true> {
    type Tree<All, Eager> = All;
}
impl ChooseTree for Bool<false> {
    type Tree<All, Eager> = Eager;
}
impl<P: Phase, M, S> Phase for Context<P, M, S> {
    type Ready = P::Ready;
}
impl<P: Phase, F, const N: usize> Phase for SelfInProvideBody<P, F, N> {
    type Ready = P::Ready;
}
impl<S> Phase for crate::init_context::WithModules<S> {
    type Ready = Bool<false>;
}
/// The export tree available to `P` at this stage of construction.
pub type Active<P, All, Eager> = <<P as Phase>::Ready as ChooseTree>::Tree<All, Eager>;

/// The module at slot `S`. `M` is a parameter, not a public associated type: it may be private.
#[doc(hidden)]
pub trait Mounted<S, M> {
    fn mounted(&self) -> &M;
}

/// Let the type holding the field establish the borrow of the module. Requiring
/// `Module: 'p` on a tree leaf would imply `'static` under a higher-ranked field bound.
#[doc(hidden)]
pub trait EagerVia<'p, T, Q, const N: usize> {
    const COUNT: usize;
    fn eager_via(&'p self, requester: &'p Q, index: usize) -> Option<T>;
}

impl<'p, T, P: Mounted<S, M>, M: EagerVia<'p, T, Q, N>, S, Q, const N: usize> EagerVia<'p, T, Q, N>
    for Context<P, M, S>
{
    const COUNT: usize = M::COUNT;
    #[inline(always)]
    fn eager_via(&'p self, requester: &'p Q, index: usize) -> Option<T> {
        self.provider.mounted().eager_via(requester, index)
    }
}

impl<P: Mounted<S, M>, S, M, F, const N: usize> Mounted<S, M> for SelfInProvideBody<P, F, N> {
    #[inline(always)]
    fn mounted(&self) -> &M {
        (**self).mounted()
    }
}

/// A module's private resolution context, parameterized by the exact import slot.
#[repr(transparent)]
pub struct Context<P, M, S> {
    module: PhantomData<M>,
    slot: PhantomData<fn() -> S>,
    pub(crate) provider: P,
}

impl<P, M, S> Context<P, M, S> {
    #[doc(hidden)]
    #[inline(always)]
    pub fn of(provider: &P) -> &Self {
        // SAFETY: `Context` is repr(transparent) over P. The two markers are zero-sized,
        // impose no validity requirements, and the borrow is not extended.
        unsafe { &*(provider as *const P as *const Self) }
    }
}

impl<P: Mounted<S, M>, M: Mounted<K, Child>, S, K, Child> Mounted<K, Child> for Context<P, M, S> {
    #[inline(always)]
    fn mounted(&self) -> &Child {
        self.provider.mounted().mounted()
    }
}

// Rebase decorator requests when crossing a module boundary. The previous source in the
// caller is before the module's slot, not before its child's slot.
#[doc(hidden)]
pub trait ParentBound<S> {
    type Bound;
}
impl<S> ParentBound<S> for NoBound {
    type Bound = NoBound;
}
impl<S, F, I> ParentBound<S> for Own<F, I> {
    type Bound = Own<F, S>;
}

#[doc(hidden)]
pub struct Parent<R, S>(PhantomData<fn() -> (R, S)>);
impl<C, R: Request<C>, S> Request<C> for Parent<R, S>
where
    R::Bound: ParentBound<S>,
{
    type Value = R::Value;
    type Bound = <R::Bound as ParentBound<S>>::Bound;
    const FIXED: bool = R::FIXED;
    const BORROW: bool = R::BORROW;
}

#[doc(hidden)]
pub trait SelectLocal<P, R, C, S> {
    type Key;
}
impl<P, R, C, S, N, B, A> SelectLocal<P, R, C, S> for (Bool<true>, N, B, A) {
    type Key = Self;
}
impl<P, R, C, S, N, B, A> SelectLocal<P, R, C, S> for (Bool<false>, N, B, A)
where
    P: KeyOf<Parent<R, S>, C>,
    P::K: OuterKey,
    <P::K as OuterKey>::Gives: Inherit<P::K>,
{
    type Key = <<P::K as OuterKey>::Gives as Inherit<P::K>>::Key;
}

#[doc(hidden)]
pub struct Up<K>(PhantomData<fn() -> K>);
#[doc(hidden)]
pub trait Inherit<K> {
    type Key;
}
impl<K> Inherit<K> for Bool<true> {
    type Key = (Bool<true>, Up<K>, Bool<false>, At<0>);
}
// Construct injectables here so their dependencies use the same private sources.
impl<K> Inherit<K> for Bool<false> {
    type Key = Inject;
}

impl<P: Phase, M: KeyFrom<R, (P::Ready, C)>, S, R, C> KeyOf<R, C> for Context<P, M, S>
where
    M::K: SelectLocal<P, R, C, S>,
{
    type K = <M::K as SelectLocal<P, R, C, S>>::Key;
}

// Keep the recursive bound on the context, not on the blanket impl for every T.
// Otherwise rustdoc tries to prove `T: Resolve<..., Parent<Parent<...>>>` indefinitely.
pub trait FromParent<'p, T, R, K> {
    fn resolve_parent(&'p self) -> T;
}
impl<'p, P, M, S, R, T, K> FromParent<'p, T, R, K> for Context<P, M, S>
where
    T: Resolve<'p, P, Parent<R, S>, K>,
{
    #[inline(always)]
    fn resolve_parent(&'p self) -> T {
        T::resolve(&self.provider)
    }
}

impl<'p, P: FromParent<'p, T, R, K>, R, T, K>
    Resolve<'p, P, R, (Bool<true>, Up<K>, Bool<false>, At<0>)> for T
{
    #[inline(always)]
    fn resolve(provider: &'p P) -> T {
        provider.resolve_parent()
    }
}

impl<'p, P, M, S, T> Provider<'p, T> for Context<P, M, S>
where
    Self: KeyOf<Dep<T>, &'p ()>,
    T: Resolve<'p, Self, Dep<T>, <Self as KeyOf<Dep<T>, &'p ()>>::K>,
{
    #[inline(always)]
    fn provide(&'p self) -> T {
        resolve::<Dep<T>, Self>(self)
    }
}

impl<'p, P: Mounted<S, M>, M, S, T, K> ProvideAt<'p, T, K> for Context<P, M, S>
where
    M: RefInjectable<'p, K, T, P, S>,
{
    #[inline(always)]
    fn provide_at(&'p self) -> T {
        self.provider.mounted().inject(&self.provider)
    }
}
impl<'p, P: Mounted<S, M>, M, S, T, K> ProvideAtBorrow<'p, T, K> for Context<P, M, S>
where
    M: RefInjectableBorrow<'p, K, T, P, S>,
{
    #[inline(always)]
    fn provide_at_borrow(&'p self) -> T {
        self.provider.mounted().inject_borrow(&self.provider)
    }
}
impl<'p, P: Mounted<S, M>, M, S, T, K> ImportAt<'p, K, T> for Context<P, M, S>
where
    M: ImportVia<'p, K, T, Self>,
{
    #[inline(always)]
    fn nth_export(&'p self, index: usize) -> Option<T> {
        self.provider.mounted().nth_export_via(self, index)
    }
    #[inline(always)]
    fn fold_exports<B: Flow, const REV: bool>(
        &'p self,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        self.provider
            .mounted()
            .fold_export_via(self, range, init, f)
    }
}
impl<'p, P: OwnerOf<'p, S>, M, S, K> OwnerOf<'p, K> for Context<P, M, S> {
    type Owner = Context<P::Owner, M, S>;
    #[inline(always)]
    fn owner(&'p self) -> &'p Self::Owner {
        Context::of(self.provider.owner())
    }
}
impl<'p, P: InScope<'p, T>, M, S, T> InScope<'p, T> for Context<P, M, S> {
    #[inline(always)]
    fn scope(&'p self) -> &'p T {
        self.provider.scope()
    }
}

/// Iterate the nearest layer with matches, using the same selection as a single request.
#[doc(hidden)]
pub trait LocalIteration<'p, T, P, M, S> {
    const LEN: usize;
    fn nth(context: &'p Context<P, M, S>, index: usize) -> Option<T>;
    fn fold<B: Flow, const REV: bool>(
        context: &'p Context<P, M, S>,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B;
}
impl<'p, T, P: Iterable<'p, T>, M, S, N, Borrow, A> LocalIteration<'p, T, P, M, S>
    for (Bool<false>, N, Borrow, A)
{
    const LEN: usize = P::LEN;
    #[inline]
    fn nth(context: &'p Context<P, M, S>, index: usize) -> Option<T> {
        context.provider.nth_value(index)
    }
    #[inline(always)]
    fn fold<B: Flow, const REV: bool>(
        context: &'p Context<P, M, S>,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        context.provider.fold_values(range, init, f)
    }
}
/// Access to the full local tree, including non-forwarded imports.
#[doc(hidden)]
pub trait LocalValues<'p, T, P, S> {
    const COUNT: usize;
    fn nth_local(&'p self, provider: &'p P, index: usize) -> Option<T>;
    fn fold_local<B: Flow, const REV: bool>(
        &'p self,
        provider: &'p P,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B;
}
impl<'p, T, P: Mounted<S, M>, M: LocalValues<'p, T, P, S>, S, N, Borrow, A>
    LocalIteration<'p, T, P, M, S> for (Bool<true>, N, Borrow, A)
{
    const LEN: usize = M::COUNT;
    #[inline]
    fn nth(context: &'p Context<P, M, S>, index: usize) -> Option<T> {
        context
            .provider
            .mounted()
            .nth_local(&context.provider, index)
    }
    #[inline(always)]
    fn fold<B: Flow, const REV: bool>(
        context: &'p Context<P, M, S>,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        context
            .provider
            .mounted()
            .fold_local(&context.provider, range, init, f)
    }
}
impl<'p, T, P: Phase, M: KeyFrom<Dep<T>, (P::Ready, &'p ())>, S> Iterable<'p, T>
    for Context<P, M, S>
where
    M::K: LocalIteration<'p, T, P, M, S>,
{
    type Iter
        = Iter<'p, Self, T>
    where
        Self: 'p;
    const LEN: usize = M::K::LEN;
    #[inline]
    fn iter(&'p self) -> Self::Iter {
        Iter::new(self)
    }
    #[inline]
    fn nth_value(&'p self, index: usize) -> Option<T> {
        M::K::nth(self, index)
    }
    #[inline(always)]
    fn fold_values<B: Flow, const REV: bool>(
        &'p self,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        M::K::fold(self, range, init, f)
    }
}

/// Select earlier decorators first, then imports (including private ones), then the caller.
pub struct Local<E, Imports>(PhantomData<(E, Imports)>);

/// `N` forwards a completed child's exports, `E` its eager exports during construction.
pub struct ReExport<M, const N: usize, const E: usize>(PhantomData<fn() -> M>);

/// Forward only eager exports while an enclosing provider is under construction.
pub struct EagerChild<M, const N: usize, const E: usize>(PhantomData<fn() -> M>);
impl<'p, T, M: AsModule, const N: usize, const E: usize> ExportTree<T, &'p ()>
    for EagerChild<M, N, E>
where
    M::Module: ModuleExports<T, &'p ()>,
{
    const LAST: usize = <ReExport<M, N, E> as ExportTree<T, &'p ()>>::EAGER_LAST;
    const BORROW: bool = true;
    const FIXED_LAST: usize = <ReExport<M, N, E> as ExportTree<T, &'p ()>>::EAGER_FIXED_LAST;
}
const impl<'p, T, M: AsModule, const N: usize, const E: usize>
    crate::type_selection::LastBelow<T, &'p ()> for EagerChild<M, N, E>
where
    M::Module: ModuleExports<T, &'p ()>,
{
    fn last_below(bound: usize) -> crate::type_selection::Last {
        // Compare the original import position, but dispatch via its eager forwarding key.
        if N < bound && M::Module::EAGER_LAST != 0 {
            crate::type_selection::Last {
                number: E,
                borrow: true,
                fixed: if M::Module::EAGER_FIXED_LAST != 0 {
                    E
                } else {
                    0
                },
            }
        } else {
            crate::type_selection::Last::NONE
        }
    }
}
impl<'p, T, M, P, S: 'p, Child, const N: usize, const E: usize> IterateExports<'p, T, M, P, S>
    for EagerChild<Child, N, E>
where
    M: EagerVia<'p, T, Context<P, M, S>, N>,
{
    const COUNT: usize = M::COUNT;
    #[inline]
    fn nth(module: &'p M, provider: &'p P, index: usize) -> Option<T> {
        module.eager_via(Context::of(provider), index)
    }
}

impl<'p, T, M: AsModule, const N: usize, const E: usize> ExportTree<T, &'p ()> for ReExport<M, N, E>
where
    M::Module: ModuleExports<T, &'p ()>,
{
    const LAST: usize = if M::Module::LAST == 0 { 0 } else { N };
    const FIXED_LAST: usize = if M::Module::FIXED_LAST == 0 { 0 } else { N };
    const BORROW: bool = true;
    const EAGER_LAST: usize = if M::Module::EAGER_LAST == 0 { 0 } else { E };
    const EAGER_FIXED_LAST: usize = if M::Module::EAGER_FIXED_LAST == 0 {
        0
    } else {
        E
    };
}

const impl<'p, T, M: AsModule, const N: usize, const E: usize>
    crate::type_selection::LastBelow<T, &'p ()> for ReExport<M, N, E>
where
    M::Module: ModuleExports<T, &'p ()>,
{
    fn last_below(bound: usize) -> crate::type_selection::Last {
        <ModuleLeaf<M, N> as crate::type_selection::LastBelow<T, &'p ()>>::last_below(bound)
    }
}

impl<'p, T, M, P, S: 'p, Child, const N: usize, const E: usize> IterateExports<'p, T, M, P, S>
    for ReExport<Child, N, E>
where
    ModuleLeaf<Child, N>: IterateTree<'p, T, Context<P, M, S>>,
{
    const COUNT: usize = <ModuleLeaf<Child, N> as IterateTree<'p, T, Context<P, M, S>>>::COUNT;
    #[inline]
    fn nth(_: &'p M, provider: &'p P, index: usize) -> Option<T> {
        <ModuleLeaf<Child, N> as IterateTree<'p, T, Context<P, M, S>>>::nth(
            Context::of(provider),
            index,
        )
    }
    #[inline]
    fn fold<B: Flow, const REV: bool>(
        _: &'p M,
        provider: &'p P,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        <ModuleLeaf<Child, N> as IterateTree<'p, T, Context<P, M, S>>>::fold(
            Context::of(provider),
            range,
            init,
            f,
        )
    }
}
