//! Compile-time selection. The macros combine local lookup tables with balanced import trees.
//! Iteration uses typed leaves. These appear in impl bounds and constant bodies, never as
//! public associated types: the leaves can name private dependencies and imports.
//! Only nject uses generic const arguments, and `gca!` calls take only type parameters (hiding
//! lifetimes behind a context type `C`) so `rustdoc` can evaluate impls in downstream crates.
//! The context carries the provider borrow (`&'prov ()`), never the provider type: a generic
//! provider selects without bounds when its sources don't use its parameters.
//! Type identity finds candidates (ignoring lifetimes); the selected factory must actually
//! return the requested Rust type. No value is cast.
//!
//! The traits are hidden from the docs so that their impls on user types are too.

use crate::__private::{AsModule, RefInjectable};
use crate::Provider;
use crate::traversal::Traversal;
use core::marker::{PhantomData, gca};

// `type_info::of` is `TypeId::of` without its `'static` bound.
pub(crate) const fn same<A, B>() -> bool {
    core::mem::type_info::of::<A>() == core::mem::type_info::of::<B>()
}

/// A type written as a function of the provider borrow (ex: `for<'b> fn(&'b ()) -> &'b T`, for
/// `&'prov T`), with its value at the borrow of the context `C` (`&'prov ()`). Unlike the type,
/// the function is valid in bounds without the generic params it uses outliving `'prov`: else a
/// bound for every provider borrow (`for<'p>`, ex: in generic code) would require them to be
/// `'static`.
#[doc(hidden)]
pub trait OfBorrow<C> {
    /// The type at the borrow of `C`.
    type Value;
}

impl<'prov, F: FnOnce(&'prov ()) -> V, V> OfBorrow<&'prov ()> for F {
    type Value = V;
}

/// A source numbered from 1 (`0` selects the injectable fallback).
pub struct At<const N: usize>;
/// A `#[provide]` or module export, of type `F` at the provider borrow (see `OfBorrow`).
pub struct Leaf<F, const N: usize>(PhantomData<fn() -> F>);
/// An imported module in declaration order.
pub struct ModuleLeaf<M, const N: usize>(PhantomData<fn() -> M>);
/// A balanced pair of source trees.
pub struct Node<L, R>(PhantomData<(L, R)>);
/// No sources.
pub struct Empty;

/// Last source of type `T`. Context `C` is `&'prov ()` for a module's exports and a provider's
/// sources.
#[doc(hidden)]
pub trait ExportTree<T, C> {
    /// Last matching source number, or zero.
    const LAST: usize;
    /// Whether the last matching source is given with `ProvideAtBorrow` to a temporary provider:
    /// a long reference, or a module (see `crate::short`).
    const BORROW: bool = false;
    /// The last matching source whose type doesn't name the provider borrow (see `names_borrow`),
    /// or zero: the last one that a request as written can get from a temporary provider, which
    /// only lends the others for its borrow (see `crate::resolve::Request::FIXED`).
    const FIXED_LAST: usize = Self::LAST;
    /// `LAST`, among the sources given while a struct is being created, by its temporary provider
    /// and `init!`: not a module's `#[lazy]` export (see `crate::lazy`).
    const EAGER_LAST: usize = Self::LAST;
    /// `BORROW`, for `EAGER_LAST`.
    const EAGER_BORROW: bool = Self::BORROW;
    /// `FIXED_LAST`, among the sources of `EAGER_LAST`.
    const EAGER_FIXED_LAST: usize = Self::FIXED_LAST;
}

/// Whether a type written as a function of the provider borrow `F` (see `OfBorrow`) names the
/// borrow: whether `F` differs from the function returning its type at the borrow of `C` for every
/// borrow. A type id keeps the lifetimes bound by a function pointer, and erases the others.
#[doc(hidden)]
pub const fn names_borrow<F: OfBorrow<C>, C>() -> bool {
    !same::<F, for<'b> fn(&'b ()) -> F::Value>()
}

impl<T, C> ExportTree<T, C> for Empty {
    const LAST: usize = 0;
}

impl<T, C, F: OfBorrow<C>, const N: usize> ExportTree<T, C> for Leaf<F, N> {
    const LAST: usize = if same::<T, F::Value>() { N } else { 0 };
    const FIXED_LAST: usize = if same::<T, F::Value>() && !names_borrow::<F, C>() {
        N
    } else {
        0
    };
}

impl<T, C, L: ExportTree<T, C>, R: ExportTree<T, C>> ExportTree<T, C> for Node<L, R> {
    const LAST: usize = if R::LAST != 0 { R::LAST } else { L::LAST };
    const BORROW: bool = if R::LAST != 0 { R::BORROW } else { L::BORROW };
    const FIXED_LAST: usize = if R::FIXED_LAST != 0 {
        R::FIXED_LAST
    } else {
        L::FIXED_LAST
    };
    const EAGER_LAST: usize = if R::EAGER_LAST != 0 {
        R::EAGER_LAST
    } else {
        L::EAGER_LAST
    };
    const EAGER_BORROW: bool = if R::EAGER_LAST != 0 {
        R::EAGER_BORROW
    } else {
        L::EAGER_BORROW
    };
    const EAGER_FIXED_LAST: usize = if R::EAGER_FIXED_LAST != 0 {
        R::EAGER_FIXED_LAST
    } else {
        L::EAGER_FIXED_LAST
    };
}

/// Exports of a module, on its struct then its fields. Only the index, not the type of the export,
/// escapes the impl. `C` is `&'prov ()`: export types can name the provider borrow `'prov`.
#[doc(hidden)]
pub trait ModuleExports<T, C> {
    /// Last matching export number, in the order they are written, or zero.
    const LAST: usize;
    /// Whether the last matching export is a long reference (see `crate::short`).
    const BORROW: bool = false;
    /// Last matching export number whose type doesn't name the provider borrow, or zero: the last
    /// one that the fields of a struct can get from its temporary provider (see
    /// `ExportTree::FIXED_LAST`).
    const FIXED_LAST: usize = Self::LAST;
    /// `LAST`, among the exports given while a struct is being created (see
    /// `ExportTree::EAGER_LAST`).
    const EAGER_LAST: usize = Self::LAST;
    /// `BORROW`, for `EAGER_LAST`.
    const EAGER_BORROW: bool = Self::BORROW;
    /// `FIXED_LAST`, among the exports of `EAGER_LAST`.
    const EAGER_FIXED_LAST: usize = Self::FIXED_LAST;
}

impl<'prov, T, M: AsModule, const N: usize> ExportTree<T, &'prov ()> for ModuleLeaf<M, N>
where
    M::Module: ModuleExports<T, &'prov ()>,
{
    const LAST: usize = if M::Module::LAST != 0 { N } else { 0 };
    // Given to a temporary provider through `ModuleProvideShort`, which gives a long reference for
    // the borrow.
    const BORROW: bool = true;
    const FIXED_LAST: usize = if M::Module::FIXED_LAST != 0 { N } else { 0 };
}

const ANY<T, C, E: ExportTree<T, C>>: bool = E::LAST != 0;

/// The last source of a type numbered below a bound (see `LastBelow`).
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct Last {
    /// Its number, or zero.
    pub number: usize,
    /// Whether it is given with `ProvideAtBorrow` to a temporary provider (see
    /// `ExportTree::BORROW`).
    pub borrow: bool,
    /// The last one whose type doesn't name the provider borrow (see `ExportTree::FIXED_LAST`).
    pub fixed: usize,
}

impl Last {
    /// No source.
    pub const NONE: Self = Self {
        number: 0,
        borrow: false,
        fixed: 0,
    };

    /// This source if any, else `before`, a source numbered before it.
    const fn or(self, before: Self) -> Self {
        Self {
            number: if self.number != 0 {
                self.number
            } else {
                before.number
            },
            borrow: if self.number != 0 {
                self.borrow
            } else {
                before.borrow
            },
            fixed: if self.fixed != 0 {
                self.fixed
            } else {
                before.fixed
            },
        }
    }
}

/// `ExportTree`, among the sources numbered below a bound: for a factory input asking for the type
/// its source gives, which gets the previous source of that type (see `crate::resolve::Previous`).
/// A method, so that each bound doesn't cost an impl.
#[doc(hidden)]
pub const trait LastBelow<T, C> {
    /// The last source of `T` numbered below `bound`.
    fn last_below(bound: usize) -> Last;
}

const impl<T, C> LastBelow<T, C> for Empty {
    fn last_below(_: usize) -> Last {
        Last::NONE
    }
}

const impl<T, C, F: OfBorrow<C>, const N: usize> LastBelow<T, C> for Leaf<F, N> {
    fn last_below(bound: usize) -> Last {
        match N < bound && same::<T, F::Value>() {
            true => Last {
                number: N,
                borrow: false,
                fixed: if names_borrow::<F, C>() { 0 } else { N },
            },
            false => Last::NONE,
        }
    }
}

const impl<T, C, L: [const] LastBelow<T, C>, R: [const] LastBelow<T, C>> LastBelow<T, C>
    for Node<L, R>
{
    fn last_below(bound: usize) -> Last {
        R::last_below(bound).or(L::last_below(bound))
    }
}

const impl<'prov, T, M: AsModule, const N: usize> LastBelow<T, &'prov ()> for ModuleLeaf<M, N>
where
    M::Module: ModuleExports<T, &'prov ()>,
{
    fn last_below(bound: usize) -> Last {
        match N < bound && M::Module::LAST != 0 {
            true => Last {
                number: N,
                borrow: true,
                fixed: if M::Module::FIXED_LAST != 0 { N } else { 0 },
            },
            false => Last::NONE,
        }
    }
}

/// The selected `#[provide]`, imported module, or injectable. Implemented per provider.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot provide `{T}`",
    label = "`{T}` is not provided by `{Self}`",
    note = "`{Self}` can provide types marked `#[injectable]`, types given by its `#[provide]` attributes, and types exported (`#[export]`) by the modules it imports"
)]
pub trait ProvideAt<'prov, T, Key> {
    /// Constructs the selected value.
    fn provide_at(&'prov self) -> T;
}

/// The last matching export of a module, with its typed factory bounds.
#[doc(hidden)]
pub trait ModuleProvide<'prov, T, P, S> {
    /// Constructs the selected module export.
    fn module_provide(&'prov self, provider: &'prov P) -> T;
}

pub(crate) const MODULE_LAST<T, C, M: ModuleExports<T, C>>: usize = M::LAST;

/// A lifetime-free key projection for a module's exports.
#[doc(hidden)]
pub trait ModuleKey<T, C> {
    /// `At<N>` for the last matching export of `T`.
    type Key;
}

impl<T, C, M: ModuleExports<T, C>> ModuleKey<T, C> for M {
    type Key = At<{ gca!(MODULE_LAST::<T, C, M>) }>;
}

impl<'prov, M, P, T, S> ModuleProvide<'prov, T, P, S> for M
where
    M: ModuleKey<T, &'prov ()> + RefInjectable<'prov, <M as ModuleKey<T, &'prov ()>>::Key, T, P, S>,
{
    #[inline]
    fn module_provide(&'prov self, provider: &'prov P) -> T {
        <M as RefInjectable<'prov, <M as ModuleKey<T, &'prov ()>>::Key, T, P, S>>::inject(
            self, provider,
        )
    }
}

/// Type-level bool for selecting a branch.
pub struct Bool<const B: bool>;

/// The exports of the imported module at field index `Key` (`At<N>`, numbered from 1), iterated by
/// the provider: there, the module is known to outlive the provider borrow, as one of its fields.
/// A generic impl would need a `Module: 'prov` bound, which a bound for every provider borrow
/// (`for<'p>`) only satisfies with a `'static` module.
#[doc(hidden)]
pub trait ImportAt<'prov, Key, T> {
    /// Constructs the export of type `T` at `index`, where `index` is less than the module's count.
    fn nth_export(&'prov self, index: usize) -> Option<T>;

    #[inline]
    fn fold_exports<B, const REV: bool>(
        &'prov self,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        range.fold(init, f, |i| self.nth_export(i))
    }
}

/// In-order iteration over a provider's imports and `#[provide]`s. The provider borrow `'prov` is a
/// param of the trait, rather than a context type like `&'prov P`: a `where` clause naming that
/// type would require `P: 'prov`, which a bound for every provider borrow (`for<'p>`) only
/// satisfies with a `'static` provider.
#[doc(hidden)]
pub trait IterateTree<'prov, T, P> {
    /// Number of matching values.
    const COUNT: usize;
    /// Constructs the value at `index`, where `index < COUNT`.
    fn nth(provider: &'prov P, index: usize) -> Option<T>;
    #[inline]
    fn fold<B, const REV: bool>(
        provider: &'prov P,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        range.fold(init, f, |i| Self::nth(provider, i))
    }
}

/// In-order iteration over the exports of a module `M` (see `IterateTree`).
#[doc(hidden)]
pub trait IterateExports<'prov, T, M, P, S> {
    /// Number of matching exports.
    const COUNT: usize;
    /// Constructs the export at `index`, where `index < COUNT`.
    fn nth(module: &'prov M, provider: &'prov P, index: usize) -> Option<T>;
    #[inline]
    fn fold<B, const REV: bool>(
        module: &'prov M,
        provider: &'prov P,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        range.fold(init, f, |i| Self::nth(module, provider, i))
    }
}

impl<'prov, T, P> IterateTree<'prov, T, P> for Empty {
    const COUNT: usize = 0;

    #[inline]
    fn nth(_: &'prov P, _: usize) -> Option<T> {
        None
    }
}

impl<'prov, T, M, P, S> IterateExports<'prov, T, M, P, S> for Empty {
    const COUNT: usize = 0;

    #[inline]
    fn nth(_: &'prov M, _: &'prov P, _: usize) -> Option<T> {
        None
    }
}

impl<'prov, T, P, L: IterateTree<'prov, T, P>, R: IterateTree<'prov, T, P>> IterateTree<'prov, T, P>
    for Node<L, R>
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

    #[inline(always)]
    fn fold<B, const REV: bool>(
        provider: &'prov P,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        if range.start == range.end {
            return init;
        }
        // Small runs unroll well without monomorphizing `fold` down to every leaf.
        if L::COUNT + R::COUNT <= 8 {
            return range.fold(init, f, |i| Self::nth(provider, i));
        }
        let (left, right) = range.split(L::COUNT);
        if REV {
            let acc = R::fold(provider, right, init, f);
            L::fold(provider, left, acc, f)
        } else {
            let acc = L::fold(provider, left, init, f);
            R::fold(provider, right, acc, f)
        }
    }
}

impl<'prov, T, M, P, L, R, S> IterateExports<'prov, T, M, P, S> for Node<L, R>
where
    L: IterateExports<'prov, T, M, P, S>,
    R: IterateExports<'prov, T, M, P, S>,
{
    const COUNT: usize = L::COUNT + R::COUNT;

    #[inline]
    fn nth(module: &'prov M, provider: &'prov P, index: usize) -> Option<T> {
        if index < L::COUNT {
            L::nth(module, provider, index)
        } else {
            R::nth(module, provider, index - L::COUNT)
        }
    }

    #[inline(always)]
    fn fold<B, const REV: bool>(
        module: &'prov M,
        provider: &'prov P,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        if range.start == range.end {
            return init;
        }
        if L::COUNT + R::COUNT <= 8 {
            return range.fold(init, f, |i| Self::nth(module, provider, i));
        }
        let (left, right) = range.split(L::COUNT);
        if REV {
            let acc = R::fold(module, provider, right, init, f);
            L::fold(module, provider, left, acc, f)
        } else {
            let acc = L::fold(module, provider, left, init, f);
            R::fold(module, provider, right, acc, f)
        }
    }
}

const SAME_OF<T, C, F: OfBorrow<C>>: bool = same::<T, F::Value>();

/// Whether a leaf's type at the borrow of `C` is `T`, as an associated type: a `gca!` call can't
/// take the lifetime of `C`.
#[doc(hidden)]
pub trait LeafIs<T, C> {
    /// `Bool<true>` if the leaf's type is `T`.
    type Found;
}

impl<T, C, F: OfBorrow<C>> LeafIs<T, C> for F {
    type Found = Bool<{ gca!(SAME_OF::<T, C, F>) }>;
}

impl<'prov, T, M, P, S, F: OfBorrow<&'prov ()>, const N: usize> IterateExports<'prov, T, M, P, S>
    for Leaf<F, N>
where
    <F as LeafIs<T, &'prov ()>>::Found: IterateIf<'prov, M, N, P, T, S>,
{
    const COUNT: usize = same::<T, F::Value>() as usize;

    #[inline]
    fn nth(module: &'prov M, provider: &'prov P, _: usize) -> Option<T> {
        <<F as LeafIs<T, &'prov ()>>::Found as IterateIf<'prov, M, N, P, T, S>>::get(
            module, provider,
        )
    }
}

/// Only matching leaves require a factory for the requested output type and lifetimes.
#[doc(hidden)]
pub trait IterateIf<'prov, M, const N: usize, P, T, S> {
    fn get(module: &'prov M, provider: &'prov P) -> Option<T>;
}

impl<'prov, M: RefInjectable<'prov, At<N>, T, P, S>, const N: usize, P, T, S>
    IterateIf<'prov, M, N, P, T, S> for Bool<true>
{
    #[inline]
    fn get(module: &'prov M, provider: &'prov P) -> Option<T> {
        Some(module.inject(provider))
    }
}

impl<'prov, M, const N: usize, P, T, S> IterateIf<'prov, M, N, P, T, S> for Bool<false> {
    #[inline]
    fn get(_: &'prov M, _: &'prov P) -> Option<T> {
        None
    }
}

/// A provider's `#[provide]`, iterated with the exports of its modules.
impl<'prov, T, P, F: OfBorrow<&'prov ()>, const N: usize> IterateTree<'prov, T, P> for Leaf<F, N>
where
    <F as LeafIs<T, &'prov ()>>::Found: ProvideIf<'prov, N, P, T>,
{
    const COUNT: usize = same::<T, F::Value>() as usize;

    #[inline]
    fn nth(provider: &'prov P, _: usize) -> Option<T> {
        <<F as LeafIs<T, &'prov ()>>::Found as ProvideIf<'prov, N, P, T>>::get(provider)
    }
}

/// Only matching `#[provide]`s require a factory for the requested output type and lifetimes.
#[doc(hidden)]
pub trait ProvideIf<'prov, const N: usize, P, T> {
    fn get(provider: &'prov P) -> Option<T>;
}

impl<'prov, P: ProvideAt<'prov, T, At<N>>, const N: usize, T> ProvideIf<'prov, N, P, T>
    for Bool<true>
{
    #[inline]
    fn get(provider: &'prov P) -> Option<T> {
        Some(provider.provide_at())
    }
}

impl<'prov, const N: usize, P, T> ProvideIf<'prov, N, P, T> for Bool<false> {
    #[inline]
    fn get(_: &'prov P) -> Option<T> {
        None
    }
}

/// A module's exports of `T`. Its private tree is used only in its generated impl.
#[doc(hidden)]
pub trait IterateModule<'prov, T, P, S> {
    /// Number of matching exports.
    const COUNT: usize;
    /// Constructs the export at `index`, where `index < COUNT`.
    fn nth(&'prov self, provider: &'prov P, index: usize) -> Option<T>;
    fn fold<B, const REV: bool>(
        &'prov self,
        provider: &'prov P,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B;
}

impl<'prov, T, P: ImportAt<'prov, At<N>, T>, M: AsModule<P>, const N: usize>
    IterateTree<'prov, T, P> for ModuleLeaf<M, N>
where
    M::Module: IterateModule<'prov, T, P, crate::resolve::Number<N>>,
{
    const COUNT: usize = M::Module::COUNT;

    #[inline]
    fn nth(provider: &'prov P, index: usize) -> Option<T> {
        provider.nth_export(index)
    }

    #[inline(always)]
    fn fold<B, const REV: bool>(
        provider: &'prov P,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        provider.fold_exports(range, init, f)
    }
}

/// At least one `#[provide]` or imported module must give the requested type.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{P}` cannot iterate over `{T}`",
    label = "`{T}` is not given by a `#[provide]` of `{P}` or exported by the modules it imports",
    note = "iteration covers the types given by the `#[provide]` attributes of `{P}` and exported (`#[export]`) by the modules it imports"
)]
pub trait Exported<P, T> {}

impl<P, T> Exported<P, T> for Bool<true> {}

/// Lifetime-free projection testing whether a tree exports `T`.
#[doc(hidden)]
pub trait HasExport<T, C> {
    /// `Bool<true>` if at least one leaf exports `T`.
    type Found;
}

impl<T, C, E: ExportTree<T, C>> HasExport<T, C> for E {
    type Found = Bool<{ gca!(ANY::<T, C, E>) }>;
}

/// Iteration over the provider's sources (its imports, then its `#[provide]`s), with a compile
/// error when none gives the type.
#[doc(hidden)]
pub trait IterateSources<'prov, P, T> {
    /// Total number of matching sources.
    const LEN: usize;
    /// Constructs the value at `index`.
    fn nth_value(provider: &'prov P, index: usize) -> Option<T>;
    fn fold<B, const REV: bool>(
        provider: &'prov P,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B;
}

impl<'prov, P, T, E> IterateSources<'prov, P, T> for E
where
    E: HasExport<T, &'prov ()> + IterateTree<'prov, T, P>,
    <E as HasExport<T, &'prov ()>>::Found: Exported<P, T>,
{
    const LEN: usize = E::COUNT;

    #[inline]
    fn nth_value(provider: &'prov P, index: usize) -> Option<T> {
        E::nth(provider, index)
    }

    #[inline(always)]
    fn fold<B, const REV: bool>(
        provider: &'prov P,
        range: Traversal<REV>,
        init: B,
        f: &mut impl FnMut(B, T) -> B,
    ) -> B {
        E::fold(provider, range, init, f)
    }
}

impl<'prov, P: Provider<'prov, T>, T, R, N, B>
    crate::resolve::Resolve<'prov, P, R, (Bool<false>, N, B, At<0>)> for &'prov dyn Provider<'prov, T>
{
    #[inline]
    fn resolve(provider: &'prov P) -> Self {
        provider
    }
}
