//! `init!` keeps each constructed module in a caller-local binding. Its intermediate provider
//! holds only references, in a balanced pair tree. In particular, no local *item* needs to
//! capture the caller's type or const parameters.

use crate::__private::AsModule;
use crate::Provider;
use crate::resolve::{
    Dep, InModule, KeyOf, ListedBefore, NoBound, Number, Own, Request, Resolve, resolve,
};
use crate::short::{ModuleProvideEager, ModuleProvideEagerShort, ProvideAtBorrow};
use crate::type_selection::{At, Bool, ExportTree, ModuleExports, Node, OfBorrow, ProvideAt, same};
use core::marker::{PhantomData, gca};

/// Intermediate provider of `init!`, creating each listed module, then the value, from the exports
/// of the modules listed before it.
///
/// `S` is `()` for no modules, `&'p M` for one module, `(&'p M1, &'p M2)` for two modules,
/// or a bottom-up balanced pair tree of module references for three or more modules.
pub struct WithModules<S>(S);

impl<S> WithModules<S> {
    /// The listed modules are checked here, whatever the value created from them: a module listed
    /// twice is reported as such.
    #[inline]
    #[doc(hidden)]
    pub fn new(modules: S) -> Self
    where
        S: Valid,
    {
        Self(modules)
    }
}
impl WithModules<()> {
    #[doc(hidden)]
    pub const EMPTY: Self = Self(());
}

// Lookup contexts: exports use the provider borrow `&'prov ()`, the rest identify the module.
pub struct ByModule;
pub struct ByReference;

/// A listed module, for references to it.
pub trait Import<Module> {
    fn reference(&self) -> &Module;
}

impl<'p, T> Provider<'p, T> for WithModules<()>
where
    Self: KeyOf<Dep<T>, &'p ()>,
    T: Resolve<'p, Self, Dep<T>, <Self as KeyOf<Dep<T>, &'p ()>>::K>,
{
    #[inline]
    fn provide(&'p self) -> T {
        resolve::<Dep<T>, Self>(self)
    }
}

impl<'prov, T, L, R> ExportTree<T, &'prov ()> for (L, R)
where
    L: ExportTree<T, &'prov ()>,
    R: ExportTree<T, &'prov ()>,
{
    const LAST: usize = Node::<L, R>::LAST;
}

impl<T, L: ExportTree<T, ByModule>, R: ExportTree<T, ByModule>> ExportTree<T, ByModule> for (L, R) {
    const LAST: usize = Node::<L, R>::LAST;
}

impl<T, L, R> ExportTree<T, ByReference> for (L, R)
where
    L: ExportTree<T, ByReference>,
    R: ExportTree<T, ByReference>,
{
    const LAST: usize = Node::<L, R>::LAST;
}

/// The lookup context of the exports of the modules listed before the module `X`, at the borrow of
/// `C` (`&'prov ()`): for an export asking for the type it gives (see
/// `crate::resolve::Previous`). The listed modules aren't numbered: a subtree with `X` skips it and
/// what follows, and a subtree without it is looked up as usual, being before it.
pub struct ModulesBefore<C, X>(PhantomData<fn() -> (C, X)>);

impl<'prov, T, M: ModuleExports<T, &'prov ()>, X> ExportTree<T, ModulesBefore<&'prov (), X>>
    for &M
{
    const LAST: usize = if same::<M, X>() { 0 } else { M::EAGER_LAST };
}

impl<'prov, T, L, R, X> ExportTree<T, ModulesBefore<&'prov (), X>> for (L, R)
where
    L: ExportTree<X, ByModule> + ExportTree<T, ModulesBefore<&'prov (), X>>,
    R: ExportTree<T, ModulesBefore<&'prov (), X>>,
{
    const LAST: usize = if <L as ExportTree<X, ByModule>>::LAST != 0 {
        <L as ExportTree<T, ModulesBefore<&'prov (), X>>>::LAST
    } else if <R as ExportTree<T, ModulesBefore<&'prov (), X>>>::LAST != 0 {
        <R as ExportTree<T, ModulesBefore<&'prov (), X>>>::LAST
    } else {
        <L as ExportTree<T, ModulesBefore<&'prov (), X>>>::LAST
    };
}

/// Whether `Lookup` takes the right subtree `R` of a pair rather than `L`, in a context: the last
/// one with a match, or for `ModulesBefore`, the left one if it has the module.
#[doc(hidden)]
pub trait PickRight<T, L, R> {
    const RIGHT: bool;
}

impl<'prov, T, L, R: ExportTree<T, &'prov ()>> PickRight<T, L, R> for &'prov () {
    const RIGHT: bool = R::LAST != 0;
}

impl<T, L, R: ExportTree<T, ByModule>> PickRight<T, L, R> for ByModule {
    const RIGHT: bool = R::LAST != 0;
}

impl<'prov, T, L, R, X> PickRight<T, L, R> for ModulesBefore<&'prov (), X>
where
    L: ExportTree<X, ByModule>,
    R: ExportTree<T, ModulesBefore<&'prov (), X>>,
{
    const RIGHT: bool = <L as ExportTree<X, ByModule>>::LAST == 0 && R::LAST != 0;
}

const RIGHT<T, C: PickRight<T, L, R>, L, R>: bool = C::RIGHT;

// A module's `#[lazy]` exports are given once the provider created is complete (see `crate::lazy`).
impl<'prov, T, M: ModuleExports<T, &'prov ()>> ExportTree<T, &'prov ()> for &M {
    const LAST: usize = M::EAGER_LAST;
}

impl<T, M> ExportTree<T, ByModule> for &M {
    const LAST: usize = same::<M, T>() as usize;
}

impl<T, M> ExportTree<T, ByReference> for &M {
    const LAST: usize = same::<&M, T>() as usize;
}

/// A checked path to the matching module. The borrow is tied to the registry, just as on
/// a regular provider. The block form keeps its registries and modules alive together.
///
/// The calls into the module happen in the impl for `&'m M`, where `&'p &'m M` implies `M: 'p`: a
/// generic impl would need that bound, which a bound for every provider borrow (`for<'p>`) only
/// satisfies with a `'static` module.
pub trait Lookup<T, C> {
    type Module;
    fn get(&self) -> &Self::Module;
    fn module_provide<'p, V, P>(&'p self, provider: &'p P) -> V
    where
        Self::Module: ModuleProvideEager<'p, V, P>;
    fn module_provide_short<'p, V, P>(&'p self, provider: &'p P) -> V
    where
        Self::Module: ModuleProvideEagerShort<'p, V, P>;
}

impl<T, C, M> Lookup<T, C> for &M {
    type Module = M;
    #[inline]
    fn get(&self) -> &M {
        self
    }
    #[inline]
    fn module_provide<'p, V, P>(&'p self, provider: &'p P) -> V
    where
        M: ModuleProvideEager<'p, V, P>,
    {
        M::module_provide_eager(self, provider)
    }
    #[inline]
    fn module_provide_short<'p, V, P>(&'p self, provider: &'p P) -> V
    where
        M: ModuleProvideEagerShort<'p, V, P>,
    {
        M::module_provide_eager_short(self, provider)
    }
}

pub trait Branch<T, C, L, R> {
    type Module;
    fn get(pair: &(L, R)) -> &Self::Module;
    fn module_provide<'p, V, P>(pair: &'p (L, R), provider: &'p P) -> V
    where
        Self::Module: ModuleProvideEager<'p, V, P>;
    fn module_provide_short<'p, V, P>(pair: &'p (L, R), provider: &'p P) -> V
    where
        Self::Module: ModuleProvideEagerShort<'p, V, P>;
}

impl<T, C, L, R: Lookup<T, C>> Branch<T, C, L, R> for Bool<true> {
    type Module = R::Module;
    #[inline]
    fn get(pair: &(L, R)) -> &Self::Module {
        pair.1.get()
    }
    #[inline]
    fn module_provide<'p, V, P>(pair: &'p (L, R), provider: &'p P) -> V
    where
        Self::Module: ModuleProvideEager<'p, V, P>,
    {
        pair.1.module_provide(provider)
    }
    #[inline]
    fn module_provide_short<'p, V, P>(pair: &'p (L, R), provider: &'p P) -> V
    where
        Self::Module: ModuleProvideEagerShort<'p, V, P>,
    {
        pair.1.module_provide_short(provider)
    }
}

impl<T, C, L: Lookup<T, C>, R> Branch<T, C, L, R> for Bool<false> {
    type Module = L::Module;
    #[inline]
    fn get(pair: &(L, R)) -> &Self::Module {
        pair.0.get()
    }
    #[inline]
    fn module_provide<'p, V, P>(pair: &'p (L, R), provider: &'p P) -> V
    where
        Self::Module: ModuleProvideEager<'p, V, P>,
    {
        pair.0.module_provide(provider)
    }
    #[inline]
    fn module_provide_short<'p, V, P>(pair: &'p (L, R), provider: &'p P) -> V
    where
        Self::Module: ModuleProvideEagerShort<'p, V, P>,
    {
        pair.0.module_provide_short(provider)
    }
}

const HAS<T, C, E: ExportTree<T, C>>: bool = E::LAST != 0;

impl<T, C: PickRight<T, L, R>, L, R> Lookup<T, C> for (L, R)
where
    Bool<{ gca!(RIGHT::<T, C, L, R>) }>: Branch<T, C, L, R>,
{
    type Module = <Bool<{ gca!(RIGHT::<T, C, L, R>) }> as Branch<T, C, L, R>>::Module;
    #[inline]
    fn get(&self) -> &Self::Module {
        <Bool<{ gca!(RIGHT::<T, C, L, R>) }> as Branch<T, C, L, R>>::get(self)
    }
    #[inline]
    fn module_provide<'p, V, P>(&'p self, provider: &'p P) -> V
    where
        Self::Module: ModuleProvideEager<'p, V, P>,
    {
        <Bool<{ gca!(RIGHT::<T, C, L, R>) }> as Branch<T, C, L, R>>::module_provide(self, provider)
    }
    #[inline]
    fn module_provide_short<'p, V, P>(&'p self, provider: &'p P) -> V
    where
        Self::Module: ModuleProvideEagerShort<'p, V, P>,
    {
        <Bool<{ gca!(RIGHT::<T, C, L, R>) }> as Branch<T, C, L, R>>::module_provide_short(
            self, provider,
        )
    }
}

// Separate impls for `&M` and `(L, R)` rather than blanket `S`: `WithModules<()>` lists no module.
impl<M> Import<M> for WithModules<&M> {
    #[inline]
    fn reference(&self) -> &M {
        self.0
    }
}

impl<M, L, R> Import<M> for WithModules<(L, R)>
where
    (L, R): Lookup<M, ByModule, Module = M>,
{
    #[inline]
    fn reference(&self) -> &M {
        self.0.get()
    }
}

/// The source of `T` in the listed modules: `2` for an export, `1` for a listed module (a reference
/// to it), `0` for none.
const SOURCE<T, C, S: ExportTree<T, C> + ExportTree<T, ByReference>>: usize =
    if <S as ExportTree<T, C>>::LAST != 0 {
        2
    } else if <S as ExportTree<T, ByReference>>::LAST != 0 {
        1
    } else {
        0
    };

const INIT_FOUND<R: Request<C>, C, S>: bool = SOURCE::<R::Value, C, S> != 0
where
    S: ExportTree<R::Value, C> + ExportTree<R::Value, ByReference>;
const INIT_NUMBER<R: Request<C>, C, S>: usize = SOURCE::<R::Value, C, S>
where
    S: ExportTree<R::Value, C> + ExportTree<R::Value, ByReference>;
// An export for the borrow: a long reference for the borrow (see `crate::short`).
const INIT_BORROW<R: Request<C>, C, S>: bool = SOURCE::<R::Value, C, S> == 2 && R::BORROW
where
    S: ExportTree<R::Value, C> + ExportTree<R::Value, ByReference>;

// The key of a request (see `KeyOf`): the listed modules and their exports, else the value
// injected with the intermediate provider.
impl<R, C> KeyOf<R, C> for WithModules<()> {
    type K = (Bool<false>, At<0>, Bool<false>, At<0>);
}

/// The key of a request `Q` to the intermediate provider of the listed modules `S` (see `KeyOf`),
/// by the bound of the request (see `crate::resolve::Bound`).
#[doc(hidden)]
pub trait InitKey<Q, C, S> {
    type K;
}

impl<Q: Request<C>, C, S> InitKey<Q, C, S> for NoBound
where
    S: ExportTree<Q::Value, C> + ExportTree<Q::Value, ByReference>,
{
    type K = (
        Bool<{ gca!(INIT_FOUND::<Q, C, S>) }>,
        At<{ gca!(INIT_NUMBER::<Q, C, S>) }>,
        Bool<{ gca!(INIT_BORROW::<Q, C, S>) }>,
        At<0>,
    );
}

// Only a provider's `#[provide]` and a temporary provider's values have a number: the listed
// modules give the last source.
impl<Q: Request<C>, C, S, F, const N: usize> InitKey<Q, C, S> for Own<F, Number<N>>
where
    NoBound: InitKey<Q, C, S>,
{
    type K = <NoBound as InitKey<Q, C, S>>::K;
}

const OWN<Q: Request<C>, C, F: OfBorrow<C>>: bool = same::<Q::Value, F::Value>();

// An export asking for the type it gives: the exports of the modules listed before its module.
impl<Q: Request<C>, C, S, F: OfBorrow<C>, X> InitKey<Q, C, S> for Own<F, InModule<X>>
where
    Bool<{ gca!(OWN::<Q, C, F>) }>: OwnInitKey<Q, C, S, X>,
{
    type K = <Bool<{ gca!(OWN::<Q, C, F>) }> as OwnInitKey<Q, C, S, X>>::K;
}

/// `InitKey` for an export of the module `X`, by whether the request asks for its type.
#[doc(hidden)]
pub trait OwnInitKey<Q, C, S, X> {
    type K;
}

impl<Q: Request<C>, C, S, X> OwnInitKey<Q, C, S, X> for Bool<false>
where
    NoBound: InitKey<Q, C, S>,
{
    type K = <NoBound as InitKey<Q, C, S>>::K;
}

const BEFORE_FOUND<Q: Request<C>, C, S: ExportTree<Q::Value, ModulesBefore<C, X>>, X>: bool =
    S::LAST != 0;
const BEFORE_BORROW<Q: Request<C>, C, S: ExportTree<Q::Value, ModulesBefore<C, X>>, X>: bool =
    S::LAST != 0 && Q::BORROW;

impl<Q: Request<C>, C, S, X> OwnInitKey<Q, C, S, X> for Bool<true>
where
    S: ExportTree<Q::Value, ModulesBefore<C, X>>,
{
    type K = (
        Bool<{ gca!(BEFORE_FOUND::<Q, C, S, X>) }>,
        ListedBefore<X>,
        Bool<{ gca!(BEFORE_BORROW::<Q, C, S, X>) }>,
        At<0>,
    );
}

// Separate impls for one module (`&M`) and for several (`(L, R)`), rather than for any `S`: the
// impl for `WithModules<()>` would then be one of two candidates, and rustc would report a missing
// dependency as the value that `init!` can't create, rather than with its type.
macro_rules! with_modules_impls {
    ($modules:ty, [$($generics:tt)*]) => {
        impl<$($generics)*, Q: Request<C>, C> KeyOf<Q, C> for WithModules<$modules>
        where
            Q::Bound: InitKey<Q, C, $modules>,
        {
            type K = <Q::Bound as InitKey<Q, C, $modules>>::K;
        }

        impl<'p, $($generics)*, T> Provider<'p, T> for WithModules<$modules>
        where
            Self: KeyOf<Dep<T>, &'p ()>,
            T: Resolve<'p, Self, Dep<T>, <Self as KeyOf<Dep<T>, &'p ()>>::K>,
        {
            #[inline]
            fn provide(&'p self) -> T {
                resolve::<Dep<T>, Self>(self)
            }
        }
    };
}

with_modules_impls!(&'m M, ['m, M]);
with_modules_impls!((L, R), [L, R]);

impl<'p: 'out, 'out, M, S> ProvideAt<'p, &'out M, At<1>> for WithModules<S>
where
    Self: Import<M>,
{
    #[inline]
    fn provide_at(&'p self) -> &'out M {
        self.reference()
    }
}

impl<'p, T, S: Lookup<T, &'p ()>> ProvideAt<'p, T, At<2>> for WithModules<S>
where
    S::Module: ModuleProvideEager<'p, T, Self>,
{
    #[inline]
    fn provide_at(&'p self) -> T {
        self.0.module_provide(self)
    }
}

impl<'p, T, S: Lookup<T, &'p ()>> ProvideAtBorrow<'p, T, At<2>> for WithModules<S>
where
    S::Module: ModuleProvideEagerShort<'p, T, Self>,
{
    #[inline]
    fn provide_at_borrow(&'p self) -> T {
        self.0.module_provide_short(self)
    }
}

impl<'p, T, S, X> crate::resolve::ProvideListedBefore<'p, T, X> for WithModules<S>
where
    S: Lookup<T, ModulesBefore<&'p (), X>>,
    S::Module: ModuleProvideEager<'p, T, Self>,
{
    #[inline]
    fn provide_listed_before(&'p self) -> T {
        self.0.module_provide(self)
    }
}

impl<'p, T, S, X> crate::resolve::ProvideListedBeforeBorrow<'p, T, X> for WithModules<S>
where
    S: Lookup<T, ModulesBefore<&'p (), X>>,
    S::Module: ModuleProvideEagerShort<'p, T, Self>,
{
    #[inline]
    fn provide_listed_before_borrow(&'p self) -> T {
        self.0.module_provide_short(self)
    }
}

// Match the duplicate-import check for regular providers even for renamed modules and aliases.
pub trait Valid {}
#[diagnostic::on_unimplemented(
    message = "module `{M}` is listed twice in `init!`",
    label = "each module may be listed only once"
)]
pub trait Unique<M> {}
impl<M> Unique<M> for Bool<false> {}
pub trait Disjoint<R> {}
impl<M, R: ExportTree<M, ByModule>> Disjoint<R> for &M where
    Bool<{ gca!(HAS::<M, ByModule, R>) }>: Unique<M>
{
}
impl<L: Disjoint<S>, R: Disjoint<S>, S> Disjoint<S> for (L, R) {}
impl<M: AsModule> Valid for &M {}
impl<L: Valid + Disjoint<R>, R: Valid> Valid for (L, R) {}
