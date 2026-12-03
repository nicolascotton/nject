//! `init!` keeps each constructed module in a caller-local binding. Its intermediate provider
//! holds only references, in a balanced pair tree. In particular, no local *item* needs to
//! capture the caller's type or const parameters.

use crate::type_selection::{
    At, Bool, ExportTree, IterateModule, IterateSources, IterateTree, Node, same,
};
use crate::{
    Import, ImportFamily, Injectable, Iter, Iterable, ModuleExports, ModuleFamily, ModuleProvide,
    Provider,
};
use core::marker::gca;

/// Intermediate provider of `init!`. Generic code can use this type (or [`with_modules!`](crate::with_modules))
/// in a [`Provider`] bound when selection depends on a generic argument.
///
/// `S` is `()` for no modules, `&'p M` for one module, `(&'p M1, &'p M2)` for two modules,
/// or a bottom-up balanced pair tree of module references for three or more modules. Prefer
/// [`with_modules!`](crate::with_modules) when bounding three or more modules.
pub struct WithModules<S>(S);

impl<S> WithModules<S> {
    #[inline]
    #[doc(hidden)]
    pub fn new(modules: S) -> Self {
        Self(modules)
    }
}
impl WithModules<()> {
    #[doc(hidden)]
    pub const EMPTY: Self = Self(());
}

// Lookup contexts: public exports use &'prov P, the rest identify the module itself.
pub struct ByModule;
pub struct ByFamily;
pub struct ByReference;

impl<'p, T: Injectable<'p, Self>> Provider<'p, T> for WithModules<()> {
    #[inline]
    fn provide(&'p self) -> T {
        T::inject(self)
    }
}

impl<T, C, L: ExportTree<T, C>, R: ExportTree<T, C>> ExportTree<T, C> for (L, R) {
    const LAST: usize = Node::<L, R>::LAST;
}

impl<'prov, T, P, M: ModuleExports<T, &'prov P>> ExportTree<T, &'prov P> for &M {
    const LAST: usize = M::LAST;
}

impl<T, M> ExportTree<T, ByModule> for &M {
    const LAST: usize = same::<M, T>() as usize;
}

impl<T, M: ModuleFamily> ExportTree<T, ByFamily> for &M {
    const LAST: usize = same::<M::Family, T>() as usize;
}

impl<T, M> ExportTree<T, ByReference> for &M {
    const LAST: usize = same::<&M, T>() as usize;
}

/// A checked path to the matching module. The borrow is tied to the registry, just as on
/// a regular provider. The block form keeps its registries and modules alive together.
pub trait Lookup<T, C> {
    type Module;
    fn get(&self) -> &Self::Module;
}

impl<T, C, M> Lookup<T, C> for &M {
    type Module = M;
    #[inline]
    fn get(&self) -> &M {
        self
    }
}

pub trait Branch<T, C, L, R> {
    type Module;
    fn get(pair: &(L, R)) -> &Self::Module;
}

impl<T, C, L, R: Lookup<T, C>> Branch<T, C, L, R> for Bool<true> {
    type Module = R::Module;
    #[inline]
    fn get(pair: &(L, R)) -> &Self::Module {
        pair.1.get()
    }
}

impl<T, C, L: Lookup<T, C>, R> Branch<T, C, L, R> for Bool<false> {
    type Module = L::Module;
    #[inline]
    fn get(pair: &(L, R)) -> &Self::Module {
        pair.0.get()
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
}

// Separate impls for `&M` and `(L, R)` rather than blanket `S`: `WithModules<()>` has no
// matching `Import` impl, so missing field-export modules surface `InitProvider`'s diagnostic
// instead of failing inside `Lookup`.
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

impl<F, M: ModuleFamily<Family = F>> ImportFamily<F> for WithModules<&M> {
    type Module = M;
    #[inline]
    fn reference(&self) -> &M {
        self.0
    }
}

impl<F, M: ModuleFamily<Family = F>, L, R> ImportFamily<F> for WithModules<(L, R)>
where
    (L, R): Lookup<F, ByFamily, Module = M>,
{
    type Module = M;
    #[inline]
    fn reference(&self) -> &M {
        self.0.get()
    }
}

const SOURCE<T, C, S: ExportTree<T, C> + ExportTree<T, ByReference>>: usize =
    if <S as ExportTree<T, C>>::LAST != 0 {
        2
    } else if <S as ExportTree<T, ByReference>>::LAST != 0 {
        1
    } else {
        0
    };

pub trait InitKey<T, C> {
    type Key;
}

impl<T, C, S: ExportTree<T, C> + ExportTree<T, ByReference>> InitKey<T, C> for S {
    type Key = At<{ gca!(SOURCE::<T, C, S>) }>;
}

pub trait InitAt<'p, T, Key> {
    fn value(&'p self) -> T;
}

impl<'p, T: Injectable<'p, Self>, S> InitAt<'p, T, At<0>> for WithModules<S> {
    #[inline]
    fn value(&'p self) -> T {
        T::inject(self)
    }
}

impl<'p: 'out, 'out, M, S> InitAt<'p, &'out M, At<1>> for WithModules<S>
where
    Self: Import<M>,
{
    #[inline]
    fn value(&'p self) -> &'out M {
        self.reference()
    }
}

impl<'p, T, S: 'p, M: 'p + ModuleProvide<'p, T, Self>> InitAt<'p, T, At<2>> for WithModules<S>
where
    S: Lookup<T, &'p Self, Module = M>,
{
    #[inline]
    fn value(&'p self) -> T {
        self.0.get().module_provide(self)
    }
}

impl<'p, T, S: 'p + Valid + InitKey<T, &'p Self>> Provider<'p, T> for WithModules<S>
where
    Self: InitAt<'p, T, <S as InitKey<T, &'p Self>>::Key>,
{
    #[inline]
    fn provide(&'p self) -> T {
        <Self as InitAt<'p, T, <S as InitKey<T, &'p Self>>::Key>>::value(self)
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
impl<M: ModuleFamily> Valid for &M {}
impl<L: Valid + Disjoint<R>, R: Valid> Valid for (L, R) {}

impl<'prov, T, P: Import<M>, M: IterateModule<'prov, T, P> + 'prov> IterateTree<T, &'prov P>
    for &M
{
    const COUNT: usize = M::COUNT;

    #[inline]
    fn nth(provider: &'prov P, index: usize) -> Option<T> {
        M::nth(provider.reference(), provider, index)
    }
}

impl<'prov, T, P, L: IterateTree<T, &'prov P>, R: IterateTree<T, &'prov P>> IterateTree<T, &'prov P>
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

impl<'p, T, S: Valid + IterateSources<'p, Self, T> + 'p> Iterable<'p, T> for WithModules<S> {
    type Iter = Iter<'p, Self, T>;
    #[inline]
    fn iter(&'p self) -> Self::Iter {
        Iter::new(self)
    }
    const LEN: usize = S::LEN;
    #[inline]
    fn nth_export(&'p self, index: usize) -> Option<T> {
        S::nth_export(self, index)
    }
}
