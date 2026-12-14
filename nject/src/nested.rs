//! Module composition. Children resolve against their immediate parent, independently of
//! which provider imports that parent. Only explicitly forwarded children enter its public tree.

use crate::__private::AsModule;
use crate::type_selection::{ExportTree, IterateExports, IterateTree, ModuleExports, ModuleLeaf};
use core::marker::PhantomData;

/// Select earlier decorators first, then imports (including private ones), then the caller.
pub struct Local<E, Imports>(PhantomData<(E, Imports)>);

/// `N` forwards a completed child's exports, `E` its eager exports during construction.
pub struct ReExport<M, const N: usize, const E: usize>(PhantomData<fn() -> M>);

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

impl<'p, T, M, P, S, Child, const N: usize, const E: usize> IterateExports<'p, T, M, P, S>
    for ReExport<Child, N, E>
where
    ModuleLeaf<Child, N>: IterateTree<'p, T, M>,
{
    const COUNT: usize = <ModuleLeaf<Child, N> as IterateTree<'p, T, M>>::COUNT;
    #[inline]
    fn nth(module: &'p M, _: &'p P, index: usize) -> Option<T> {
        <ModuleLeaf<Child, N> as IterateTree<'p, T, M>>::nth(module, index)
    }
    #[inline]
    fn fold<B, const REV: bool>(
        module: &'p M,
        _: &'p P,
        range: crate::traversal::Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        <ModuleLeaf<Child, N> as IterateTree<'p, T, M>>::fold(module, range, init, f)
    }
}
