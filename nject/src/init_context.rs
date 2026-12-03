//! `init!` keeps each constructed module in a caller-local binding. Its intermediate provider
//! holds only references, in a balanced pair tree. In particular, no local *item* needs to
//! capture the caller's type or const parameters.

use crate::type_selection::{Bool, ExportTree, IterateSources, ModuleLeaf, Node, same};
use crate::{
    Import, ImportFamily, Injectable, Iter, Iterable, ModuleExports, ModuleFamily, ModuleProvide,
    Provider,
};
use core::marker::gca;

/// Intermediate provider of `init!`. Generic code can use this type in a `Provider` bound
/// when selection depends on a generic argument. `S` is a module reference, or a balanced
/// pair of subtrees of references in declaration order (`()` for no modules).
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

impl<'prov, T, P, M: ModuleExports<'prov, T, P>> ExportTree<T, &'prov P> for &M {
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

impl<M, S> Import<M> for WithModules<S>
where
    S: Lookup<M, ByModule, Module = M>,
{
    #[inline]
    fn reference(&self) -> &M {
        self.0.get()
    }
}

impl<F, M: ModuleFamily<Family = F>, S: Lookup<F, ByFamily, Module = M>> ImportFamily<F>
    for WithModules<S>
{
    type Module = M;
    #[inline]
    fn reference(&self) -> &M {
        self.0.get()
    }
}

const SOURCE<'p, T, S: 'p + ExportTree<T, &'p WithModules<S>> + ExportTree<T, ByReference>>: usize =
    if <S as ExportTree<T, &'p WithModules<S>>>::LAST != 0 {
        2
    } else if <S as ExportTree<T, ByReference>>::LAST != 0 {
        1
    } else {
        0
    };

pub trait InitAt<'p, T, const N: usize> {
    fn value(&'p self) -> T;
}

impl<'p, T: Injectable<'p, Self>, S> InitAt<'p, T, 0> for WithModules<S> {
    #[inline]
    fn value(&'p self) -> T {
        T::inject(self)
    }
}

impl<'p: 'out, 'out, M, S> InitAt<'p, &'out M, 1> for WithModules<S>
where
    Self: Import<M>,
{
    #[inline]
    fn value(&'p self) -> &'out M {
        self.reference()
    }
}

impl<'p, T, S: 'p, M: 'p + ModuleProvide<'p, T, Self>> InitAt<'p, T, 2> for WithModules<S>
where
    S: Lookup<T, &'p Self, Module = M>,
{
    #[inline]
    fn value(&'p self) -> T {
        self.0.get().module_provide(self)
    }
}

impl<'p, T, S: 'p + Valid + ExportTree<T, &'p Self> + ExportTree<T, ByReference>> Provider<'p, T>
    for WithModules<S>
where
    Self: InitAt<'p, T, { gca!(SOURCE::<'p, T, S>) }>,
{
    #[inline]
    fn provide(&'p self) -> T {
        <Self as InitAt<'p, T, { gca!(SOURCE::<'p, T, S>) }>>::value(self)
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

pub trait Shape {
    type Tree;
}
impl<M> Shape for &M {
    type Tree = ModuleLeaf<M, 1>;
}
impl<L: Shape, R: Shape> Shape for (L, R) {
    type Tree = Node<L::Tree, R::Tree>;
}

impl<'p, T, S: Valid + Shape + 'p> Iterable<'p, T> for WithModules<S>
where
    S::Tree: IterateSources<'p, Self, T>,
{
    type Iter = Iter<'p, Self, T>;
    #[inline]
    fn iter(&'p self) -> Self::Iter {
        Iter::new(self)
    }
    const LEN: usize = S::Tree::LEN;
    #[inline]
    fn nth_export(&'p self, index: usize) -> Option<T> {
        S::Tree::nth_export(self, index)
    }
}
