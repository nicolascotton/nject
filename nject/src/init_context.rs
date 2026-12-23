//! `init!` constructs a list in declaration order. Each occurrence has its own number,
//! just like an import field. A decorator can therefore wrap an earlier instance of
//! the same type. Intermediate providers only borrow the modules. The final step can
//! transfer modules whose constructors are independent of the construction context.

use crate::nested::Mounted;
use crate::partial::{Inspect, Type};
use crate::resolve::{Bound, Dep, KeyOf, Number, Request, Resolve, resolve};
use crate::sequence::Earlier;
use crate::short::{ModuleKeyEager, ProvideAtBorrow, RefShort};
use crate::type_selection::{At, Bool, Less, ModuleExports, ProvideAt, Same, Test, same};
use crate::{Iter, Iterable, Provider};
use core::marker::{PhantomData, gca};

/// A constructor with no injected inputs or declared borrow of its provider.
#[doc(hidden)]
pub trait Standalone {}

// An earlier export may supply a module instead of its no-input constructor, with
// a borrow hidden in a generic argument or alias. Each module except the first
// occurs in a right subtree, and can only borrow bindings to its left.
trait NoBorrow {}
impl NoBorrow for Bool<false> {}
impl<L: Standalone, H: Standalone> Standalone for crate::type_selection::Node<L, H>
where
    Type<H>: Inspect,
    Bool<{ gca!(<Type<H> as Inspect>::FOUND) }>: NoBorrow,
{
}

/// Rust drops fields in declaration order. Store the later subtree first so that
/// unused modules drop in reverse construction order, including during unwinding.
#[doc(hidden)]
pub struct Pair<L, H> {
    later: H,
    earlier: L,
}
impl<L, H> Pair<L, H> {
    #[inline(always)]
    pub fn new(earlier: L, later: H) -> Self {
        Self { later, earlier }
    }
}

#[doc(hidden)]
pub struct Binding<M, List, const N: usize>(pub M, PhantomData<fn() -> List>);
impl<M, List, const N: usize> Binding<M, List, N> {
    #[inline(always)]
    pub fn new(value: M, _: PhantomData<List>) -> Self {
        Self(value, PhantomData)
    }
}

/// Autoref selects the borrowing implementation unless the entire chain can move.
#[doc(hidden)]
pub trait FinishBinding {
    type Slot;
    fn finish_binding(self) -> Self::Slot;
}

impl<M: crate::__private::AsModule<Module = M>, List: Standalone, const N: usize> FinishBinding
    for Binding<M, List, N>
{
    type Slot = Owned<M, N>;
    #[inline(always)]
    fn finish_binding(self) -> Self::Slot {
        Owned(Some(self.0))
    }
}
impl<'m, M: crate::__private::AsModule, List, const N: usize> FinishBinding
    for &'m Binding<M, List, N>
{
    type Slot = Listed<'m, M::Module, N>;
    #[inline(always)]
    fn finish_binding(self) -> Self::Slot {
        Listed(self.0.as_module())
    }
}

/// A balanced tree of `Listed` modules, or `()` for the empty list.
pub struct WithModules<S>(S);

impl<S> WithModules<S> {
    #[inline]
    #[doc(hidden)]
    pub fn new(modules: S) -> Self {
        Self(modules)
    }

    #[doc(hidden)]
    #[inline(always)]
    pub fn finish<'p, T>(&'p mut self) -> T
    where
        Self: KeyOf<Dep<T>, &'p ()>,
        T: Resolve<'p, Self, Dep<T>, <Self as KeyOf<Dep<T>, &'p ()>>::K>,
    {
        match <T as Resolve<'p, Self, Dep<T>, <Self as KeyOf<Dep<T>, &'p ()>>::K>>::assemble(self) {
            Some(value) => value,
            None => resolve::<Dep<T>, Self>(self),
        }
    }
}
impl WithModules<()> {
    #[doc(hidden)]
    pub const EMPTY: Self = Self(());
}

/// A reference to the module at position `N` in the list.
pub struct Listed<'m, M, const N: usize>(pub &'m M);

/// Construction sees the public export tree with lazy leaves removed.
#[doc(hidden)]
pub trait EagerValues<'p, T, P, S> {
    const COUNT: usize;
    fn nth_eager(&'p self, provider: &'p P, index: usize) -> Option<T>;
}

pub trait ListedValues<'p, T, P> {
    const COUNT: usize;
    fn nth(&'p self, provider: &'p P, index: usize) -> Option<T>;
}

impl<'p, T, P, const N: usize> Before<'p, T, P, N> for () {
    const COUNT: usize = 0;
    fn before(&'p self, _: &'p P, _: usize) -> Option<T> {
        None
    }
}

impl<'p, T, P, M: EagerValues<'p, T, P, Number<N>>, const N: usize> ListedValues<'p, T, P>
    for Listed<'_, M, N>
{
    const COUNT: usize = M::COUNT;
    #[inline]
    fn nth(&'p self, provider: &'p P, index: usize) -> Option<T> {
        self.0.nth_eager(provider, index)
    }
}

impl<'p, T, P, M: EagerValues<'p, T, P, Number<N>>, const N: usize> ListedValues<'p, T, P>
    for Owned<M, N>
{
    const COUNT: usize = M::COUNT;
    #[inline]
    fn nth(&'p self, provider: &'p P, index: usize) -> Option<T> {
        self.get().nth_eager(provider, index)
    }
}

impl<'p, T, S: Before<'p, T, Self, { usize::MAX }>> Iterable<'p, T> for WithModules<S> {
    type Iter
        = Iter<'p, Self, T>
    where
        Self: 'p;
    const LEN: usize = S::COUNT;
    #[inline]
    fn iter(&'p self) -> Self::Iter {
        Iter::new(self)
    }
    #[inline]
    fn nth_value(&'p self, index: usize) -> Option<T> {
        self.0.before(self, index)
    }
}

// Ordinary collections visit the entire list. A decorator excludes itself and later
// leaves at the type level, before checking any factory bounds.
pub trait Before<'p, T, P, const N: usize> {
    const COUNT: usize;
    fn before(&'p self, provider: &'p P, index: usize) -> Option<T>;
}

impl<'p, T, P, L: Before<'p, T, P, N>, H: Before<'p, T, P, N>, const N: usize> Before<'p, T, P, N>
    for Pair<L, H>
{
    const COUNT: usize = L::COUNT + H::COUNT;
    #[inline]
    fn before(&'p self, provider: &'p P, index: usize) -> Option<T> {
        if index < L::COUNT {
            self.earlier.before(provider, index)
        } else {
            self.later.before(provider, index - L::COUNT)
        }
    }
}
pub trait Visit<'p, T, P, L> {
    const COUNT: usize;
    fn visit(leaf: &'p L, provider: &'p P, index: usize) -> Option<T>;
}
impl<'p, T, P, L: ListedValues<'p, T, P>> Visit<'p, T, P, L> for Bool<true> {
    const COUNT: usize = L::COUNT;
    #[inline(always)]
    fn visit(leaf: &'p L, provider: &'p P, index: usize) -> Option<T> {
        leaf.nth(provider, index)
    }
}
impl<'p, T, P, L> Visit<'p, T, P, L> for Bool<false> {
    const COUNT: usize = 0;
    #[inline(always)]
    fn visit(_: &'p L, _: &'p P, _: usize) -> Option<T> {
        None
    }
}
macro_rules! earlier_leaf {
    ($leaf:ty) => {
        impl<'p, T, P, M, const I: usize, const N: usize> Before<'p, T, P, N> for $leaf
        where
            Bool<{ gca!(<Less<I, N> as Test>::IS) }>: Visit<'p, T, P, Self>,
        {
            const COUNT: usize =
                <Bool<{ gca!(<Less<I, N> as Test>::IS) }> as Visit<'p, T, P, Self>>::COUNT;
            #[inline(always)]
            fn before(&'p self, provider: &'p P, index: usize) -> Option<T> {
                <Bool<{ gca!(<Less<I, N> as Test>::IS) }> as Visit<'p, T, P, Self>>::visit(
                    self, provider, index,
                )
            }
        }
    };
}
earlier_leaf!(Listed<'_, M, I>);
earlier_leaf!(Owned<M, I>);
impl<'p, T, S: Before<'p, T, Self, N>, const N: usize, const LOCAL: bool>
    Earlier<'p, T, Number<N>, LOCAL> for WithModules<S>
{
    const COUNT: usize = S::COUNT;
    #[inline(always)]
    fn earlier(&'p self, index: usize) -> Option<T> {
        self.0.before(self, index)
    }
}

/// A module available to be moved at the last step of `init!`.
#[doc(hidden)]
pub struct Owned<M, const N: usize>(Option<M>);

// The last matching eager export takes priority over the implicit module reference.
#[doc(hidden)]
pub trait Search<R, C> {
    const EXPORT: usize;
    const REFERENCE: usize;
}

impl<R: Request<C>, C, M: ModuleExports<R::Value, C>, const N: usize> Search<R, C>
    for Listed<'_, M, N>
where
    R::Bound: Bound<R::Value, C>,
{
    const EXPORT: usize = if N < R::Bound::BELOW && M::EAGER_LAST != 0 {
        N
    } else {
        0
    };
    const REFERENCE: usize = if N < R::Bound::BELOW && same::<R::Value, &M>() {
        N
    } else {
        0
    };
}
impl<R: Request<C>, C, M: ModuleExports<R::Value, C>, const N: usize> Search<R, C> for Owned<M, N>
where
    R::Bound: Bound<R::Value, C>,
{
    const EXPORT: usize = if N < R::Bound::BELOW && M::EAGER_LAST != 0 {
        N
    } else {
        0
    };
    const REFERENCE: usize = if N < R::Bound::BELOW && same::<R::Value, &M>() {
        N
    } else {
        0
    };
}

impl<R, C, L: Search<R, C>, H: Search<R, C>> Search<R, C> for Pair<L, H> {
    const EXPORT: usize = if H::EXPORT != 0 { H::EXPORT } else { L::EXPORT };
    const REFERENCE: usize = if H::REFERENCE != 0 {
        H::REFERENCE
    } else {
        L::REFERENCE
    };
}

/// What `S` gives for `R`.
#[doc(hidden)]
pub trait Hit<R, C> {
    const FOUND: bool;
    const INDEX: usize;
    const IS_REFERENCE: bool;
    const SHORT: bool;
}
impl<R: Request<C>, C, S: Search<R, C>> Hit<R, C> for S {
    const FOUND: bool = S::EXPORT != 0 || S::REFERENCE != 0;
    const INDEX: usize = if S::EXPORT != 0 {
        S::EXPORT
    } else {
        S::REFERENCE
    };
    const IS_REFERENCE: bool = S::EXPORT == 0 && S::REFERENCE != 0;
    const SHORT: bool = R::BORROW && S::EXPORT != 0;
}

// Keep `init!()` free of type comparisons: it also works with unknown types.
impl<R, C> KeyOf<R, C> for WithModules<()> {
    type K = crate::resolve::Inject;
}

#[doc(hidden)]
pub trait ListedKey<R, C> {
    type Key;
}
impl<R: Request<C>, C, S: Search<R, C>> ListedKey<R, C> for S {
    type Key = (
        Bool<{ gca!(<S as Hit<R, C>>::FOUND) }>,
        Entry<{ gca!(<S as Hit<R, C>>::INDEX) }, { gca!(<S as Hit<R, C>>::IS_REFERENCE) }>,
        Bool<{ gca!(<S as Hit<R, C>>::SHORT) }>,
        At<0>,
    );
}

#[doc(hidden)]
pub struct Entry<const N: usize, const REF: bool>;

macro_rules! keys {
    ($list:ty, [$($params:tt)*]) => {
        impl<$($params)*,R,C> KeyOf<R,C> for WithModules<$list> where $list:ListedKey<R,C> {
            type K=<$list as ListedKey<R,C>>::Key;
        }
    };
}
keys!(Listed<'m,M,N>, ['m,M,const N:usize]);
keys!(Owned<M,N>, [M,const N:usize]);
keys!(Pair<L, H>, [L, H]);

impl<'p, T, S> Provider<'p, T> for WithModules<S>
where
    Self: KeyOf<Dep<T>, &'p ()>,
    T: Resolve<'p, Self, Dep<T>, <Self as KeyOf<Dep<T>, &'p ()>>::K>,
{
    #[inline(always)]
    fn provide(&'p self) -> T {
        resolve::<Dep<T>, Self>(self)
    }
}

// Pick the branch containing N. Descend only into that branch, so an unrelated
// module's factory bounds never affect the request.
pub trait End {
    const LAST: usize;
}
impl<M, const N: usize> End for Listed<'_, M, N> {
    const LAST: usize = N;
}
impl<M, const N: usize> End for Owned<M, N> {
    const LAST: usize = N;
}
impl<L, H: End> End for Pair<L, H> {
    const LAST: usize = H::LAST;
}
/// Whether `N` is in `L`.
#[doc(hidden)]
pub struct IsLeft<L, const N: usize>(PhantomData<fn() -> L>);
impl<L: End, const N: usize> Test for IsLeft<L, N> {
    const IS: bool = N <= L::LAST;
}

pub trait Lookup<const N: usize> {
    type Module;
    fn get(&self) -> &Self::Module;
    // The leaf's borrow proves that its module outlives 'p. A bound `Module: 'p`
    // on the caller would require 'static in higher-ranked field constructors.
    fn give<'p, T, P, K>(&'p self, provider: &'p P) -> T
    where
        Self::Module: RefShort<'p, K, T, P, Number<N>>;
}
impl<M, const N: usize> Lookup<N> for Listed<'_, M, N> {
    type Module = M;
    #[inline(always)]
    fn get(&self) -> &M {
        self.0
    }
    #[inline(always)]
    fn give<'p, T, P, K>(&'p self, provider: &'p P) -> T
    where
        M: RefShort<'p, K, T, P, Number<N>>,
    {
        self.0.ref_short(provider)
    }
}
impl<M, const N: usize> Lookup<N> for Owned<M, N> {
    type Module = M;
    #[inline(always)]
    fn get(&self) -> &M {
        self.0.as_ref().expect("module was already moved")
    }
    #[inline(always)]
    fn give<'p, T, P, K>(&'p self, provider: &'p P) -> T
    where
        M: RefShort<'p, K, T, P, Number<N>>,
    {
        self.get().ref_short(provider)
    }
}
pub trait Branch<L, H, const N: usize> {
    type Module;
    fn get(pair: &Pair<L, H>) -> &Self::Module;
    fn give<'p, T, P, K>(pair: &'p Pair<L, H>, provider: &'p P) -> T
    where
        Self::Module: RefShort<'p, K, T, P, Number<N>>;
}
impl<L: Lookup<N>, H, const N: usize> Branch<L, H, N> for Bool<true> {
    type Module = L::Module;
    #[inline(always)]
    fn get(pair: &Pair<L, H>) -> &Self::Module {
        pair.earlier.get()
    }
    #[inline(always)]
    fn give<'p, T, P, K>(pair: &'p Pair<L, H>, provider: &'p P) -> T
    where
        Self::Module: RefShort<'p, K, T, P, Number<N>>,
    {
        pair.earlier.give::<T, P, K>(provider)
    }
}
impl<L, H: Lookup<N>, const N: usize> Branch<L, H, N> for Bool<false> {
    type Module = H::Module;
    #[inline(always)]
    fn get(pair: &Pair<L, H>) -> &Self::Module {
        pair.later.get()
    }
    #[inline(always)]
    fn give<'p, T, P, K>(pair: &'p Pair<L, H>, provider: &'p P) -> T
    where
        Self::Module: RefShort<'p, K, T, P, Number<N>>,
    {
        pair.later.give::<T, P, K>(provider)
    }
}
impl<L: End, H, const N: usize> Lookup<N> for Pair<L, H>
where
    Bool<{ gca!(<IsLeft<L, N> as Test>::IS) }>: Branch<L, H, N>,
{
    type Module = <Bool<{ gca!(<IsLeft<L, N> as Test>::IS) }> as Branch<L, H, N>>::Module;
    #[inline(always)]
    fn get(&self) -> &Self::Module {
        <Bool<{ gca!(<IsLeft<L, N> as Test>::IS) }> as Branch<L, H, N>>::get(self)
    }
    #[inline(always)]
    fn give<'p, T, P, K>(&'p self, provider: &'p P) -> T
    where
        Self::Module: RefShort<'p, K, T, P, Number<N>>,
    {
        <Bool<{ gca!(<IsLeft<L, N> as Test>::IS) }> as Branch<L, H, N>>::give::<T, P, K>(
            self, provider,
        )
    }
}

impl<M, S: Lookup<N, Module = M>, const N: usize> Mounted<Number<N>, M> for WithModules<S> {
    #[inline(always)]
    fn mounted(&self) -> &M {
        self.0.get()
    }
}

// Not listed by the errors about a missing dependency, among the types that can be provided.
#[diagnostic::do_not_recommend]
impl<'p: 'out, 'out, M, S: Lookup<N, Module = M>, R, const N: usize>
    Resolve<'p, WithModules<S>, R, (Bool<true>, Entry<N, true>, Bool<false>, At<0>)> for &'out M
{
    #[inline(always)]
    fn resolve(provider: &'p WithModules<S>) -> Self {
        provider.0.get()
    }
}

impl<'p, T, S, R, const N: usize>
    Resolve<'p, WithModules<S>, R, (Bool<true>, Entry<N, false>, Bool<false>, At<0>)> for T
where
    WithModules<S>: ProvideAt<'p, T, At<N>>,
{
    #[inline(always)]
    fn resolve(provider: &'p WithModules<S>) -> Self {
        provider.provide_at()
    }
}
impl<'p, T, S, R, const N: usize>
    Resolve<'p, WithModules<S>, R, (Bool<true>, Entry<N, false>, Bool<true>, At<0>)> for T
where
    WithModules<S>: ProvideAtBorrow<'p, T, At<N>>,
{
    #[inline(always)]
    fn resolve(provider: &'p WithModules<S>) -> Self {
        provider.provide_at_borrow()
    }
}
impl<'p, T, S: Lookup<N>, const N: usize> ProvideAt<'p, T, At<N>> for WithModules<S>
where
    S::Module: ModuleKeyEager<T, &'p ()>
        + RefShort<'p, <S::Module as ModuleKeyEager<T, &'p ()>>::Written, T, Self, Number<N>>,
{
    #[inline(always)]
    fn provide_at(&'p self) -> T {
        self.0
            .give::<T, Self, <S::Module as ModuleKeyEager<T, &'p ()>>::Written>(self)
    }
}
impl<'p, T, S: Lookup<N>, const N: usize> ProvideAtBorrow<'p, T, At<N>> for WithModules<S>
where
    S::Module: ModuleKeyEager<T, &'p ()>
        + RefShort<'p, <S::Module as ModuleKeyEager<T, &'p ()>>::Short, T, Self, Number<N>>,
{
    #[inline(always)]
    fn provide_at_borrow(&'p self) -> T {
        self.0
            .give::<T, Self, <S::Module as ModuleKeyEager<T, &'p ()>>::Short>(self)
    }
}

/// Prefer an existing module to a second construction. `COUNT` allows a complete
/// preflight before taking any values, including repeated imports through aliases.
#[doc(hidden)]
pub trait Take<T> {
    const COUNT: usize = 0;
    /// Zero-based position of the first match, meaningful only when COUNT > 0.
    const FIRST: usize = 0;
    fn take(&mut self) -> Option<T> {
        None
    }
}
impl<T> Take<T> for () {}
impl<T, M, const N: usize> Take<T> for Listed<'_, M, N> {}
impl<T, S: Take<T>> Take<T> for WithModules<S> {
    const COUNT: usize = S::COUNT;
    const FIRST: usize = S::FIRST;
    #[inline(always)]
    fn take(&mut self) -> Option<T> {
        self.0.take()
    }
}
impl<T, L: Take<T>, H: Take<T>> Take<T> for Pair<L, H> {
    const COUNT: usize = L::COUNT + H::COUNT;
    const FIRST: usize = if L::COUNT != 0 { L::FIRST } else { H::FIRST };
    #[inline(always)]
    fn take(&mut self) -> Option<T> {
        self.earlier.take().or_else(|| self.later.take())
    }
}
pub trait Extract<T, M> {
    fn extract(slot: &mut Option<M>) -> Option<T>;
}
impl<T, M> Extract<T, M> for Bool<false> {
    #[inline(always)]
    fn extract(_: &mut Option<M>) -> Option<T> {
        None
    }
}
impl<T> Extract<T, T> for Bool<true> {
    #[inline(always)]
    fn extract(slot: &mut Option<T>) -> Option<T> {
        slot.take()
    }
}
impl<T, M, const N: usize> Take<T> for Owned<M, N>
where
    Bool<{ gca!(<Same<T, M> as Test>::IS) }>: Extract<T, M>,
{
    const COUNT: usize = <Same<T, M> as Test>::IS as usize;
    const FIRST: usize = N - 1;
    #[inline(always)]
    fn take(&mut self) -> Option<T> {
        <Bool<{ gca!(<Same<T, M> as Test>::IS) }> as Extract<T, M>>::extract(&mut self.0)
    }
}
impl<T, P, M, S> Take<T> for crate::nested::Context<P, M, S> {}
impl<T, P, F, const N: usize> Take<T> for crate::view::SelfInProvideBody<P, F, N> {}

/// One record per destination field. Only `init!` instantiates this check; ordinary
/// injection doesn't need a separate type comparison for every pair of fields.
#[doc(hidden)]
pub const fn import<T, P: Take<T>, K: crate::resolve::OuterKey>() -> (usize, usize) {
    (P::FIRST, if K::GIVES { 0 } else { P::COUNT })
}

/// Check multiplicity before taking the first module. All aliases of a type share
/// its first slot. Count requests in blocks of N slots so even a list containing
/// extra modules needs only O(N) scratch space and O(list length + N) const work.
#[doc(hidden)]
pub const fn can_assemble<const N: usize>(imports: [(usize, usize); N]) -> bool {
    let mut start = 0;
    loop {
        let mut used = [0; N];
        let mut more = false;
        let mut i = 0;
        while i < N {
            let (first, available) = imports[i];
            if available == 0 {
                return false;
            }
            if first >= start {
                let slot = first - start;
                if slot >= N {
                    more = true;
                } else {
                    used[slot] += 1;
                    if used[slot] > available {
                        return false;
                    }
                }
            }
            i += 1;
        }
        if !more {
            return true;
        }
        start += N;
    }
}
