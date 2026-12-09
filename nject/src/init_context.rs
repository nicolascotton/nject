//! `init!` keeps each constructed module in a caller-local binding. Its intermediate provider
//! holds only references, in a balanced pair tree. In particular, no local *item* needs to
//! capture the caller's type or const parameters.

use crate::__private::AsModule;
use crate::resolve::{Dep, KeyOf, Request, Resolve, resolve};
use crate::short::{IterateModuleShort, ModuleProvideShort, ProvideAtBorrow};
use crate::type_selection::{
    At, Bool, ExportTree, IterateAll, IterateModule, IterateSources, IterateTree, ModuleExports,
    ModuleProvide, Node, ProvideAt, same,
};
use crate::{Iter, Iterable, Provider};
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

/// A listed module, for references to it and the iteration over its exports.
pub trait Import<Module> {
    fn reference(&self) -> &Module;
    /// The export at `index`, where the module is known to outlive the borrow (see `Lookup`).
    fn nth_export<'p, V>(&'p self, index: usize) -> Option<V>
    where
        Self: Sized,
        Module: IterateModule<'p, V, Self>;
    /// The export at `index` for a temporary provider: long references for the borrow (see
    /// `crate::short`).
    fn nth_export_short<'p, V>(&'p self, index: usize) -> Option<V>
    where
        Self: Sized,
        Module: IterateModuleShort<'p, V, Self>;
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

impl<T, C, L: ExportTree<T, C>, R: ExportTree<T, C>> ExportTree<T, C> for (L, R) {
    const LAST: usize = Node::<L, R>::LAST;
}

impl<'prov, T, M: ModuleExports<T, &'prov ()>> ExportTree<T, &'prov ()> for &M {
    const LAST: usize = M::LAST;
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
        Self::Module: ModuleProvide<'p, V, P>;
    fn module_provide_short<'p, V, P>(&'p self, provider: &'p P) -> V
    where
        Self::Module: ModuleProvideShort<'p, V, P>;
    fn nth_export<'p, V, P>(&'p self, provider: &'p P, index: usize) -> Option<V>
    where
        Self::Module: IterateModule<'p, V, P>;
    fn nth_export_short<'p, V, P>(&'p self, provider: &'p P, index: usize) -> Option<V>
    where
        Self::Module: IterateModuleShort<'p, V, P>;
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
        M: ModuleProvide<'p, V, P>,
    {
        M::module_provide(self, provider)
    }
    #[inline]
    fn module_provide_short<'p, V, P>(&'p self, provider: &'p P) -> V
    where
        M: ModuleProvideShort<'p, V, P>,
    {
        M::module_provide_short(self, provider)
    }
    #[inline]
    fn nth_export<'p, V, P>(&'p self, provider: &'p P, index: usize) -> Option<V>
    where
        M: IterateModule<'p, V, P>,
    {
        M::nth(self, provider, index)
    }
    #[inline]
    fn nth_export_short<'p, V, P>(&'p self, provider: &'p P, index: usize) -> Option<V>
    where
        M: IterateModuleShort<'p, V, P>,
    {
        M::nth_short(self, provider, index)
    }
}

pub trait Branch<T, C, L, R> {
    type Module;
    fn get(pair: &(L, R)) -> &Self::Module;
    fn module_provide<'p, V, P>(pair: &'p (L, R), provider: &'p P) -> V
    where
        Self::Module: ModuleProvide<'p, V, P>;
    fn module_provide_short<'p, V, P>(pair: &'p (L, R), provider: &'p P) -> V
    where
        Self::Module: ModuleProvideShort<'p, V, P>;
    fn nth_export<'p, V, P>(pair: &'p (L, R), provider: &'p P, index: usize) -> Option<V>
    where
        Self::Module: IterateModule<'p, V, P>;
    fn nth_export_short<'p, V, P>(pair: &'p (L, R), provider: &'p P, index: usize) -> Option<V>
    where
        Self::Module: IterateModuleShort<'p, V, P>;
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
        Self::Module: ModuleProvide<'p, V, P>,
    {
        pair.1.module_provide(provider)
    }
    #[inline]
    fn module_provide_short<'p, V, P>(pair: &'p (L, R), provider: &'p P) -> V
    where
        Self::Module: ModuleProvideShort<'p, V, P>,
    {
        pair.1.module_provide_short(provider)
    }
    #[inline]
    fn nth_export<'p, V, P>(pair: &'p (L, R), provider: &'p P, index: usize) -> Option<V>
    where
        Self::Module: IterateModule<'p, V, P>,
    {
        pair.1.nth_export(provider, index)
    }
    #[inline]
    fn nth_export_short<'p, V, P>(pair: &'p (L, R), provider: &'p P, index: usize) -> Option<V>
    where
        Self::Module: IterateModuleShort<'p, V, P>,
    {
        pair.1.nth_export_short(provider, index)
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
        Self::Module: ModuleProvide<'p, V, P>,
    {
        pair.0.module_provide(provider)
    }
    #[inline]
    fn module_provide_short<'p, V, P>(pair: &'p (L, R), provider: &'p P) -> V
    where
        Self::Module: ModuleProvideShort<'p, V, P>,
    {
        pair.0.module_provide_short(provider)
    }
    #[inline]
    fn nth_export<'p, V, P>(pair: &'p (L, R), provider: &'p P, index: usize) -> Option<V>
    where
        Self::Module: IterateModule<'p, V, P>,
    {
        pair.0.nth_export(provider, index)
    }
    #[inline]
    fn nth_export_short<'p, V, P>(pair: &'p (L, R), provider: &'p P, index: usize) -> Option<V>
    where
        Self::Module: IterateModuleShort<'p, V, P>,
    {
        pair.0.nth_export_short(provider, index)
    }
}

const HAS<T, C, E: ExportTree<T, C>>: bool = E::LAST != 0;

impl<T, C, L, R: ExportTree<T, C>> Lookup<T, C> for (L, R)
where
    Bool<{ gca!(HAS::<T, C, R>) }>: Branch<T, C, L, R>,
{
    type Module = <Bool<{ gca!(HAS::<T, C, R>) }> as Branch<T, C, L, R>>::Module;
    #[inline]
    fn get(&self) -> &Self::Module {
        <Bool<{ gca!(HAS::<T, C, R>) }> as Branch<T, C, L, R>>::get(self)
    }
    #[inline]
    fn module_provide<'p, V, P>(&'p self, provider: &'p P) -> V
    where
        Self::Module: ModuleProvide<'p, V, P>,
    {
        <Bool<{ gca!(HAS::<T, C, R>) }> as Branch<T, C, L, R>>::module_provide(self, provider)
    }
    #[inline]
    fn module_provide_short<'p, V, P>(&'p self, provider: &'p P) -> V
    where
        Self::Module: ModuleProvideShort<'p, V, P>,
    {
        <Bool<{ gca!(HAS::<T, C, R>) }> as Branch<T, C, L, R>>::module_provide_short(self, provider)
    }
    #[inline]
    fn nth_export<'p, V, P>(&'p self, provider: &'p P, index: usize) -> Option<V>
    where
        Self::Module: IterateModule<'p, V, P>,
    {
        <Bool<{ gca!(HAS::<T, C, R>) }> as Branch<T, C, L, R>>::nth_export(self, provider, index)
    }
    #[inline]
    fn nth_export_short<'p, V, P>(&'p self, provider: &'p P, index: usize) -> Option<V>
    where
        Self::Module: IterateModuleShort<'p, V, P>,
    {
        <Bool<{ gca!(HAS::<T, C, R>) }> as Branch<T, C, L, R>>::nth_export_short(
            self, provider, index,
        )
    }
}

// Separate impls for `&M` and `(L, R)` rather than blanket `S`: `WithModules<()>` lists no module.
impl<M> Import<M> for WithModules<&M> {
    #[inline]
    fn reference(&self) -> &M {
        self.0
    }
    #[inline]
    fn nth_export<'p, V>(&'p self, index: usize) -> Option<V>
    where
        M: IterateModule<'p, V, Self>,
    {
        Lookup::<M, ByModule>::nth_export(&self.0, self, index)
    }
    #[inline]
    fn nth_export_short<'p, V>(&'p self, index: usize) -> Option<V>
    where
        M: IterateModuleShort<'p, V, Self>,
    {
        Lookup::<M, ByModule>::nth_export_short(&self.0, self, index)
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
    #[inline]
    fn nth_export<'p, V>(&'p self, index: usize) -> Option<V>
    where
        M: IterateModule<'p, V, Self>,
    {
        self.0.nth_export(self, index)
    }
    #[inline]
    fn nth_export_short<'p, V>(&'p self, index: usize) -> Option<V>
    where
        M: IterateModuleShort<'p, V, Self>,
    {
        self.0.nth_export_short(self, index)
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

// Separate impls for one module (`&M`) and for several (`(L, R)`), rather than for any `S`: the
// impl for `WithModules<()>` would then be one of two candidates, and rustc would report a missing
// dependency as the value that `init!` can't create, rather than with its type.
macro_rules! with_modules_impls {
    ($modules:ty, [$($generics:tt)*]) => {
        impl<$($generics)*, Q: Request<C>, C> KeyOf<Q, C> for WithModules<$modules>
        where
            $modules: ExportTree<Q::Value, C> + ExportTree<Q::Value, ByReference>,
        {
            type K = (
                Bool<{ gca!(INIT_FOUND::<Q, C, $modules>) }>,
                At<{ gca!(INIT_NUMBER::<Q, C, $modules>) }>,
                Bool<{ gca!(INIT_BORROW::<Q, C, $modules>) }>,
                At<0>,
            );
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
    S::Module: ModuleProvide<'p, T, Self>,
{
    #[inline]
    fn provide_at(&'p self) -> T {
        self.0.module_provide(self)
    }
}

impl<'p, T, S: Lookup<T, &'p ()>> ProvideAtBorrow<'p, T, At<2>> for WithModules<S>
where
    S::Module: ModuleProvideShort<'p, T, Self>,
{
    #[inline]
    fn provide_at_borrow(&'p self) -> T {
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

impl<'prov, T, P: Import<M>, M: IterateModule<'prov, T, P>> IterateTree<'prov, T, P> for &M {
    const COUNT: usize = M::COUNT;

    #[inline]
    fn nth(provider: &'prov P, index: usize) -> Option<T> {
        provider.nth_export(index)
    }
}

impl<'prov, T, P, L: IterateTree<'prov, T, P>, R: IterateTree<'prov, T, P>> IterateTree<'prov, T, P>
    for (L, R)
{
    const COUNT: usize = L::COUNT + R::COUNT;

    #[inline]
    fn nth(provider: &'prov P, index: usize) -> Option<T> {
        if index < L::COUNT {
            L::nth(provider, index)
        } else {
            R::nth(provider, index - L::COUNT)
        }
    }
}

impl<'p, T, S: Valid + IterateSources<'p, Self, T>> Iterable<'p, T> for WithModules<S> {
    type Iter
        = Iter<'p, Self, T>
    where
        Self: 'p;
    #[inline]
    fn iter(&'p self) -> Self::Iter {
        Iter::new(self)
    }
    const LEN: usize = S::LEN;
    #[inline]
    fn nth_value(&'p self, index: usize) -> Option<T> {
        S::nth_value(self, index)
    }
}

impl<'p, T> IterateAll<'p, T> for WithModules<()> {
    const LEN: usize = 0;
    #[inline]
    fn nth_all(&'p self, _: usize) -> Option<T> {
        None
    }
}

impl<'p, T, S: Valid> IterateAll<'p, T> for WithModules<S>
where
    Short<S>: IterateTree<'p, T, Self>,
{
    const LEN: usize = <Short<S> as IterateTree<'p, T, Self>>::COUNT;
    #[inline]
    fn nth_all(&'p self, index: usize) -> Option<T> {
        <Short<S> as IterateTree<'p, T, Self>>::nth(self, index)
    }
}

/// The listed modules, iterated for a temporary provider: their long references for the borrow
/// (see `crate::short`).
pub struct Short<S>(PhantomData<fn() -> S>);

impl<'prov, T, P: Import<M>, M: IterateModuleShort<'prov, T, P>> IterateTree<'prov, T, P>
    for Short<&M>
{
    const COUNT: usize = M::COUNT;

    #[inline]
    fn nth(provider: &'prov P, index: usize) -> Option<T> {
        provider.nth_export_short(index)
    }
}

impl<'prov, T, P, L, R> IterateTree<'prov, T, P> for Short<(L, R)>
where
    Short<L>: IterateTree<'prov, T, P>,
    Short<R>: IterateTree<'prov, T, P>,
{
    const COUNT: usize = <Short<L> as IterateTree<'prov, T, P>>::COUNT
        + <Short<R> as IterateTree<'prov, T, P>>::COUNT;

    #[inline]
    fn nth(provider: &'prov P, index: usize) -> Option<T> {
        let left = <Short<L> as IterateTree<'prov, T, P>>::COUNT;
        if index < left {
            <Short<L> as IterateTree<'prov, T, P>>::nth(provider, index)
        } else {
            <Short<R> as IterateTree<'prov, T, P>>::nth(provider, index - left)
        }
    }
}
