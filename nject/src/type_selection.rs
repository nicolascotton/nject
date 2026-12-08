//! Compile-time selection. The macros use balanced trees in impl bounds and constant bodies,
//! never as public associated types: the leaves can name private dependencies and imports.
//! Only nject uses generic const arguments, and `gca!` calls take only type parameters (hiding
//! lifetimes behind a context type `C`) so `rustdoc` can evaluate impls in downstream crates.
//! The context carries the provider borrow (`&'prov ()`), never the provider type: a generic
//! provider selects without bounds when its sources don't use its parameters.
//! Type identity finds candidates (ignoring lifetimes); the selected factory must actually
//! return the requested Rust type. No value is cast.
//!
//! The traits are hidden from the docs so that their impls on user types are too.

use crate::__private::{AsModule, RefInjectable};
use crate::partial::{HasLifetimes, InjectField};
use crate::short::ProvideAtBorrow;
use crate::{Injectable, Provider};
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
/// sources, and `Modules` for finding an imported module.
#[doc(hidden)]
pub trait ExportTree<T, C> {
    /// Last matching source number, or zero.
    const LAST: usize;
    /// Whether the last matching source is given with `ProvideAtBorrow` to a temporary provider:
    /// a long reference, or a module (see `crate::short`).
    const BORROW: bool = false;
    /// The last matching source whose type doesn't name the provider borrow (see `names_borrow`),
    /// or zero: the last one that the fields of a struct can get from its temporary provider, which
    /// only lends the others for its borrow (see `ForField`).
    const FIXED_LAST: usize = Self::LAST;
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

const LAST<T, C, E: ExportTree<T, C>>: usize = E::LAST;
const ANY<T, C, E: ExportTree<T, C>>: bool = E::LAST != 0;

/// A type key so a provider can delegate directly to `ProvideAt` without a `gca!` in user code.
#[doc(hidden)]
pub trait Select<T, C> {
    /// `At<N>` for the last matching source.
    type Key;
}

impl<T, C, E: ExportTree<T, C>> Select<T, C> for E {
    type Key = At<{ gca!(LAST::<T, C, E>) }>;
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
pub trait ModuleProvide<'prov, T, P> {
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

impl<'prov, M, P, T> ModuleProvide<'prov, T, P> for M
where
    M: ModuleKey<T, &'prov ()> + RefInjectable<'prov, <M as ModuleKey<T, &'prov ()>>::Key, T, P>,
{
    #[inline]
    fn module_provide(&'prov self, provider: &'prov P) -> T {
        <M as RefInjectable<'prov, <M as ModuleKey<T, &'prov ()>>::Key, T, P>>::inject(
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
}

/// Lookup context for the imported modules themselves (to find a module imported twice).
pub struct Modules;

impl<T, M: AsModule, const N: usize> ExportTree<T, Modules> for ModuleLeaf<M, N> {
    const LAST: usize = if same::<T, M::Module>() { N } else { 0 };
}

/// The modules of a tree are different types, whatever the paths, aliases or generic args naming
/// them. Checked where the macros can't compare them by name.
#[doc(hidden)]
pub trait DistinctImports {}

impl DistinctImports for Empty {}

impl<M, const N: usize> DistinctImports for ModuleLeaf<M, N> {}

impl<L: DistinctImports + ImportsDisjoint<R>, R: DistinctImports> DistinctImports for Node<L, R> {}

/// No module of `Self` is imported in `O`.
#[doc(hidden)]
pub trait ImportsDisjoint<O> {}

impl<O> ImportsDisjoint<O> for Empty {}

impl<M: AsModule, const N: usize, O: Imports<M::Module>> ImportsDisjoint<O> for ModuleLeaf<M, N> where
    O::Found: ImportedOnce<M::Module>
{
}

impl<L: ImportsDisjoint<O>, R: ImportsDisjoint<O>, O> ImportsDisjoint<O> for Node<L, R> {}

/// Whether a tree imports the module `X`. An associated type rather than a `gca!` in a bound: a
/// blanket impl's bounds are evaluated by `rustdoc` for every type it documents.
#[doc(hidden)]
pub trait Imports<X> {
    /// `Bool<true>` if a leaf imports `X`.
    type Found;
}

impl<X, O: ExportTree<X, Modules>> Imports<X> for O {
    type Found = Bool<{ gca!(ANY::<X, Modules, O>) }>;
}

#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "module `{M}` is imported more than once",
    label = "`{M}` is imported more than once",
    note = "a provider imports each module once, including in its scopes, whatever the paths, aliases or generic args naming it"
)]
pub trait ImportedOnce<M> {}

impl<M> ImportedOnce<M> for Bool<false> {}

/// In-order iteration over a provider's imports and `#[provide]`s. The provider borrow `'prov` is a
/// param of the trait, rather than a context type like `&'prov P`: a `where` clause naming that type
/// would require `P: 'prov`, which a bound for every provider borrow (`for<'p>`) only satisfies with
/// a `'static` provider.
#[doc(hidden)]
pub trait IterateTree<'prov, T, P> {
    /// Number of matching values.
    const COUNT: usize;
    /// Constructs the value at `index`, where `index < COUNT`.
    fn nth(provider: &'prov P, index: usize) -> Option<T>;
}

/// In-order iteration over the exports of a module `M` (see `IterateTree`).
#[doc(hidden)]
pub trait IterateExports<'prov, T, M, P> {
    /// Number of matching exports.
    const COUNT: usize;
    /// Constructs the export at `index`, where `index < COUNT`.
    fn nth(module: &'prov M, provider: &'prov P, index: usize) -> Option<T>;
}

impl<'prov, T, P> IterateTree<'prov, T, P> for Empty {
    const COUNT: usize = 0;

    #[inline]
    fn nth(_: &'prov P, _: usize) -> Option<T> {
        None
    }
}

impl<'prov, T, M, P> IterateExports<'prov, T, M, P> for Empty {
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
}

impl<'prov, T, M, P, L, R> IterateExports<'prov, T, M, P> for Node<L, R>
where
    L: IterateExports<'prov, T, M, P>,
    R: IterateExports<'prov, T, M, P>,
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

impl<'prov, T, M, P, F: OfBorrow<&'prov ()>, const N: usize> IterateExports<'prov, T, M, P>
    for Leaf<F, N>
where
    <F as LeafIs<T, &'prov ()>>::Found: IterateIf<'prov, M, N, P, T>,
{
    const COUNT: usize = same::<T, F::Value>() as usize;

    #[inline]
    fn nth(module: &'prov M, provider: &'prov P, _: usize) -> Option<T> {
        <<F as LeafIs<T, &'prov ()>>::Found as IterateIf<'prov, M, N, P, T>>::get(module, provider)
    }
}

/// Only matching leaves require a factory for the requested output type and lifetimes.
#[doc(hidden)]
pub trait IterateIf<'prov, M, const N: usize, P, T> {
    fn get(module: &'prov M, provider: &'prov P) -> Option<T>;
}

impl<'prov, M: RefInjectable<'prov, At<N>, T, P>, const N: usize, P, T> IterateIf<'prov, M, N, P, T>
    for Bool<true>
{
    #[inline]
    fn get(module: &'prov M, provider: &'prov P) -> Option<T> {
        Some(module.inject(provider))
    }
}

impl<'prov, M, const N: usize, P, T> IterateIf<'prov, M, N, P, T> for Bool<false> {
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
pub trait IterateModule<'prov, T, P> {
    /// Number of matching exports.
    const COUNT: usize;
    /// Constructs the export at `index`, where `index < COUNT`.
    fn nth(&'prov self, provider: &'prov P, index: usize) -> Option<T>;
}

impl<'prov, T, P: ImportAt<'prov, At<N>, T>, M: AsModule<P>, const N: usize>
    IterateTree<'prov, T, P> for ModuleLeaf<M, N>
where
    M::Module: IterateModule<'prov, T, P>,
{
    const COUNT: usize = M::Module::COUNT;

    #[inline]
    fn nth(provider: &'prov P, index: usize) -> Option<T> {
        provider.nth_export(index)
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
}

/// `(Bool<true>, At<N>, Bool<borrow>)` for the last source of `T`, where `borrow` tells to give it
/// with `ProvideAtBorrow` (see `ExportTree::BORROW`), `(Bool<false>, At<0>, Bool<false>)` when no
/// source gives it. A tuple rather than a key chosen in a `where` clause: a blanket impl's bounds
/// are evaluated by `rustdoc` for every type it documents.
#[doc(hidden)]
pub trait SelectOr<T, C> {
    /// The key of the source.
    type Key;
}

const BORROW_OF<T, C, E: ExportTree<T, C>>: bool = E::BORROW;

impl<T, C, E: ExportTree<T, C>> SelectOr<T, C> for E {
    type Key = (
        <E as HasExport<T, C>>::Found,
        <E as Select<T, C>>::Key,
        Bool<{ gca!(BORROW_OF::<T, C, E>) }>,
    );
}

/// What the temporary provider creating a field of a struct asks for (see `ProvideOr`): a
/// dependency of the field, for every borrow of the temporary provider.
pub struct ForBorrow;

/// What the temporary provider creating a field of a struct asks for (see `ProvideOr`): the field
/// itself, or a factory input not naming the provider borrow. Its type can't name the borrow of the
/// temporary provider, unlike its dependencies: so it gets the last source of the temporary
/// provider not naming that borrow, as written (see `ExportTree::FIXED_LAST` and `AsWritten`), else
/// what the provider creating the struct gives, at that provider's borrow, rather than for every
/// borrow of the temporary provider. A generic arg of the struct keeps the lifetimes it names (ex:
/// `T = &'a Config`). A type that no source gives is injected with the temporary provider, unless
/// it has lifetimes (see `InjectField`).
pub struct ForField;

/// Provides `T` from the sources of a provider at the borrow `'prov`, else the value injected with
/// `Q`, borrowed for `'inj` (see `ProvideTo`). `M` tells what it is for: `ForBorrow` or `ForField`.
///
/// The temporary provider creating the fields of a struct asks the provider creating the struct
/// this way: a type that no source gives is injected with the temporary
/// provider, so that its dependencies get the sources of the fields created before. For a field, a
/// type with lifetimes is injected with the provider creating the struct (see `InjectField`).
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot provide `{T}`",
    label = "`{T}` is not provided by `{Self}`",
    note = "`{Self}` can provide types marked `#[injectable]`, types given by its `#[provide]` attributes, and types exported (`#[export]`) by the modules it imports",
    note = "the fields of a struct get what it gives with attributes on it, those after its sources the sources of the fields before them, then what the provider creating the struct gives: only providers created by nject (`#[provider]`, their scopes and `init!`) can create such a struct"
)]
pub trait ProvideOr<'prov, 'inj, T, Q, M> {
    /// Provides the value, injecting it with `injector` if no source gives it.
    fn provide_or(&'prov self, injector: &'inj Q) -> T;
}

/// Provides a field of a struct with its temporary provider `provider` (see `ForField`).
#[doc(hidden)]
#[inline(always)]
pub fn provide_field<'prov, T, P: ProvideOr<'prov, 'prov, T, P, ForField>>(
    provider: &'prov P,
) -> T {
    provider.provide_or(provider)
}

/// The selected source of a temporary provider (see `SelectFields`) for `M` (see `ProvideOr`): its
/// source for `(Bool<true>, At<N>)`, else what the provider creating the struct gives. Each
/// temporary provider implements it for its own type: a dependency of a field goes through as few
/// steps as possible, which keeps longer dependency chains within the recursion limit.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{T}` cannot be provided by `{Self}`",
    label = "`{T}` is not provided by `{Self}`",
    note = "`{Self}` is the temporary provider creating a field of a struct: it gives what the struct gives with attributes on it and the sources of the fields before it, then what the provider creating the struct gives"
)]
pub trait SourceOr<'prov, 'inj, T, Key, Q, M> {
    /// Provides the value.
    fn source_or(&'prov self, injector: &'inj Q) -> T;
}

/// What a provider `O` gives to the temporary provider of a struct it creates (`Self`, see
/// `ProvideOr`), for the key of its source of `T` (see `SelectOr`): its source, with `ProvideAt`,
/// or with `ProvideAtBorrow` to a dependency (see `crate::short`), else the value injected with the
/// temporary provider, or with `O` for a field whose type has lifetimes (see `InjectField`). A
/// trait of the temporary provider rather than of `O`: when a dependency is missing, rustc reports
/// it with this message, rather than the one of the provider's request.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{T}` cannot be provided by `{O}`",
    label = "`{T}` is not provided by `{O}`",
    note = "`{O}` can provide types marked `#[injectable]`, types given by its `#[provide]` attributes, and types exported (`#[export]`) by the modules it imports",
    note = "a field of a struct is created by a temporary provider (`{Self}`): it gives what the struct gives with attributes on it and the sources of the fields before it, then what the provider creating the struct gives"
)]
pub trait ProvideTo<'prov, 'inj, T, O, Key, M> {
    /// Provides the value from `provider`, or injects it with `self`.
    fn provide_to(&'inj self, provider: &'prov O) -> T;
}

impl<'prov, 'inj, T, O: ProvideAt<'prov, T, At<N>>, Q, const N: usize, M>
    ProvideTo<'prov, 'inj, T, O, (Bool<true>, At<N>, Bool<false>), M> for Q
{
    #[inline(always)]
    fn provide_to(&'inj self, provider: &'prov O) -> T {
        provider.provide_at()
    }
}

impl<'prov, 'inj, T, O: ProvideAtBorrow<'prov, T, At<N>>, Q, const N: usize>
    ProvideTo<'prov, 'inj, T, O, (Bool<true>, At<N>, Bool<true>), ForBorrow> for Q
{
    #[inline(always)]
    fn provide_to(&'inj self, provider: &'prov O) -> T {
        provider.provide_at_borrow()
    }
}

impl<'prov, 'inj, T, O: ProvideAt<'prov, T, At<N>>, Q, const N: usize>
    ProvideTo<'prov, 'inj, T, O, (Bool<true>, At<N>, Bool<true>), ForField> for Q
{
    #[inline(always)]
    fn provide_to(&'inj self, provider: &'prov O) -> T {
        provider.provide_at()
    }
}

impl<'prov, 'inj, T: Injectable<'inj, Q>, O, Q, K, B>
    ProvideTo<'prov, 'inj, T, O, (Bool<false>, K, B), ForBorrow> for Q
{
    #[inline(always)]
    fn provide_to(&'inj self, _: &'prov O) -> T {
        T::inject(self)
    }
}

impl<'prov, 'inj, T, O, Q, K, B> ProvideTo<'prov, 'inj, T, O, (Bool<false>, K, B), ForField> for Q
where
    T: HasLifetimes + InjectField<'prov, 'inj, O, Q, <T as HasLifetimes>::Found>,
{
    #[inline(always)]
    fn provide_to(&'inj self, provider: &'prov O) -> T {
        T::inject_field(provider, self)
    }
}

/// The values of `T` given by the sources of a provider, possibly none (unlike `Iterable`). The
/// temporary provider creating the fields of a struct iterates those of the provider creating the
/// struct, then those of the fields created before.
#[doc(hidden)]
pub trait IterateAll<'prov, T> {
    /// Number of values.
    const LEN: usize;
    /// Constructs the value at `index`, where `index < LEN`.
    fn nth_all(&'prov self, index: usize) -> Option<T>;
}

/// The number of values of `IterateAll`, with the borrow in a context type (`&'prov ()`).
#[doc(hidden)]
pub trait IterateCount<T, C> {
    /// Number of values.
    const LEN: usize;
}

impl<'prov, T, P: IterateAll<'prov, T>> IterateCount<T, &'prov ()> for P {
    const LEN: usize = P::LEN;
}

const NONEMPTY<T, C, P: IterateCount<T, C>>: bool = P::LEN != 0;

/// Whether a provider iterates over at least one value of `T` (see `IterateAll`).
#[doc(hidden)]
pub trait Iterates<T, C> {
    /// `Bool<true>` if at least one value is given.
    type Found;
}

impl<T, C, P: IterateCount<T, C>> Iterates<T, C> for P {
    type Found = Bool<{ gca!(NONEMPTY::<T, C, P>) }>;
}

/// `IterateAll` with at least one value, for `Iterable`: else a compile error.
#[doc(hidden)]
pub trait IterateSome<'prov, T> {
    /// Number of values.
    const LEN: usize;
    /// Constructs the value at `index`, where `index < LEN`.
    fn nth_some(&'prov self, index: usize) -> Option<T>;
}

impl<'prov, P: IterateAll<'prov, T> + Iterates<T, &'prov ()>, T> IterateSome<'prov, T> for P
where
    <P as Iterates<T, &'prov ()>>::Found: Exported<P, T>,
{
    const LEN: usize = P::LEN;

    #[inline]
    fn nth_some(&'prov self, index: usize) -> Option<T> {
        self.nth_all(index)
    }
}

impl<'prov, P: Provider<'prov, T>, T> Injectable<'prov, P> for &'prov dyn Provider<'prov, T> {
    #[inline]
    fn inject(provider: &'prov P) -> Self {
        provider
    }
}
