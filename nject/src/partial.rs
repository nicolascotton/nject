//! The temporary provider creating a field of a struct after its sources (a provider's `#[import]`
//! and `#[provide]` fields, a module's `#[export]` fields, a scope's fields): it gives the sources
//! of the fields before it, else what the provider creating the struct gives (see `ProvideOr`).
//!
//! The macros generate it per struct: it holds the provider creating the struct, a reference to the
//! slots of the source fields, filled as they are created, and the index of the field it creates
//! (`At<K>`). Its selection only considers the sources of the fields before, so one type serves every
//! field.

use crate::short::ProvideAtBorrow;
use crate::type_selection::{At, Bool, ExportTree, IterateTree, OfBorrow, ProvideAt};
use core::any::TypeId;
use core::marker::{PhantomData, gca};
use core::mem::type_info;

/// The selection context of a temporary provider: the provider borrow, and the index of the field
/// it creates (`At<K>`).
pub struct Before<'prov, K>(PhantomData<&'prov ()>, PhantomData<fn() -> K>);

/// The sources `S` given by the fields at indexes `Min` to `Max` (`At<I>`) of a struct: a subtree of
/// its tree. A subtree whose fields are all before the field created is selected from as in a
/// provider (`&'prov ()`): rustc evaluates it once for all the fields after it. One whose fields are
/// all after is skipped. Only the subtrees around the field created depend on it: a selection goes
/// through a number of them that grows with the logarithm of the number of sources.
pub struct Fields<S, Min, Max>(
    PhantomData<fn() -> S>,
    PhantomData<fn() -> Min>,
    PhantomData<fn() -> Max>,
);

/// The number of an `At<N>`.
#[doc(hidden)]
pub trait Index {
    /// `N`.
    const N: usize;
}

impl<const N: usize> Index for At<N> {
    const N: usize = N;
}

impl<'prov, T, S: ExportTree<T, &'prov ()>, Min, Max> ExportTree<T, &'prov ()>
    for Fields<S, Min, Max>
{
    const LAST: usize = S::LAST;
}

impl<'prov, T, S, Min: Precedes<K>, Max: Precedes<K>, K> ExportTree<T, Before<'prov, K>>
    for Fields<S, Min, Max>
where
    (Max::Found, Min::Found): SelectBefore<'prov, T, K, S>,
{
    const LAST: usize = <(Max::Found, Min::Found) as SelectBefore<'prov, T, K, S>>::LAST;
}

/// The last source of `T` in the subtree `S` of the fields before the field at index `K`, by
/// whether its last field, and its first field, are before it.
#[doc(hidden)]
pub trait SelectBefore<'prov, T, K, S> {
    /// The number of the source, or `0`.
    const LAST: usize;
}

impl<'prov, T, K, S: ExportTree<T, &'prov ()>, First> SelectBefore<'prov, T, K, S>
    for (Bool<true>, First)
{
    const LAST: usize = S::LAST;
}

impl<'prov, T, K, S> SelectBefore<'prov, T, K, S> for (Bool<false>, Bool<false>) {
    const LAST: usize = 0;
}

impl<'prov, T, K, S: ExportTree<T, Before<'prov, K>>> SelectBefore<'prov, T, K, S>
    for (Bool<false>, Bool<true>)
{
    const LAST: usize = S::LAST;
}

/// The values given by the source fields of a struct (`#[provide]` and `#[export]`), at the borrow
/// of `C` (`&'prov ()`): their type, the index of their field, their number (see `At`), and whether
/// the fields get it with an impl of their own (see `AsWritten`). The temporary provider selects
/// from them in a single const, for every field: one `ExportTree` per value and field would cost
/// rustc a trait obligation and a const for each.
#[doc(hidden)]
pub trait Values<C> {
    /// The values, in the order of their fields.
    const VALUES: &'static [(TypeId, usize, usize, bool)];
}

/// The type of a value written as a function of the provider borrow `F` (see `OfBorrow`), at the
/// borrow of `C`.
#[doc(hidden)]
pub const fn value_id<F: OfBorrow<C>, C>() -> TypeId {
    type_info::of::<F::Value>()
}

/// The number of the last value of `T` given by the fields before the field at index `field`, or
/// `0`.
const fn last_value<T, C, S: Values<C>>(field: usize) -> usize {
    let id = type_info::of::<T>();
    let values = S::VALUES;
    let (mut i, mut last) = (0, 0);
    while i < values.len() {
        let (value, index, number, _) = values[i];
        if index < field && value == id {
            last = number;
        }
        i += 1;
    }
    last
}

/// The number of the last source of `T` given by the fields before the field at index `K`: their
/// values, which win, else the modules they import, in the tree `M`. `0` if none.
const LAST_BEFORE<T, C, CM, M: ExportTree<T, CM>, S: Values<C>, K: Index>: usize = {
    let value = last_value::<T, C, S>(K::N);
    if value != 0 { value } else { M::LAST }
};

const FOUND_BEFORE<T, C, CM, M: ExportTree<T, CM>, S: Values<C>, K: Index>: bool =
    LAST_BEFORE::<T, C, CM, M, S, K> != 0;

/// `(Bool<true>, At<N>)` for the last source of `T` given by the fields before the field at index
/// `K`, `(Bool<false>, At<0>)` if none (see `SelectOr`): from the values of `S` at the borrow of
/// `C`, and the modules of the tree `M` in the context `CM` (`Before<'prov, K>`).
#[doc(hidden)]
pub trait SelectFields<T, C, CM, K> {
    /// The key of the source.
    type Key;
}

impl<T, C, CM, M: ExportTree<T, CM>, S: Values<C>, K: Index> SelectFields<T, C, CM, K> for (M, S) {
    type Key = (
        Bool<{ gca!(FOUND_BEFORE::<T, C, CM, M, S, K>) }>,
        At<{ gca!(LAST_BEFORE::<T, C, CM, M, S, K>) }>,
    );
}

/// Whether the fields get the source number `K` of a temporary provider with `ProvideAt`, as
/// written, rather than for the borrow of the temporary provider (`ProvideAtBorrow`, see
/// `ForField`): a long reference, which has an impl for each, or a module. The other values have a
/// single impl.
const AS_WRITTEN<C, S: Values<C>, K: Index>: bool = {
    let values = S::VALUES;
    let (mut i, mut as_written) = (0, true);
    while i < values.len() {
        let (_, _, number, long) = values[i];
        if number == K::N {
            as_written = long;
        }
        i += 1;
    }
    as_written
};

/// Whether the fields get the source `K` of a temporary provider with `ProvideAt` (see
/// `AS_WRITTEN`), from its values `Self`, at the borrow of `C`.
#[doc(hidden)]
pub trait AsWritten<C, K> {
    /// `Bool<true>` for `ProvideAt`.
    type Found;
}

impl<C, S: Values<C>, K: Index> AsWritten<C, K> for S {
    type Found = Bool<{ gca!(AS_WRITTEN::<C, S, K>) }>;
}

/// The source `K` of a temporary provider, given to a field with `ProvideAt` for `Bool<true>`, else
/// with `ProvideAtBorrow` (see `AsWritten`).
#[doc(hidden)]
pub trait FieldAt<'prov, T, K, Found> {
    /// Constructs the source.
    fn field_at(&'prov self) -> T;
}

impl<'prov, T, P: ProvideAt<'prov, T, K>, K> FieldAt<'prov, T, K, Bool<true>> for P {
    #[inline(always)]
    fn field_at(&'prov self) -> T {
        self.provide_at()
    }
}

impl<'prov, T, P: ProvideAtBorrow<'prov, T, K>, K> FieldAt<'prov, T, K, Bool<false>> for P {
    #[inline(always)]
    fn field_at(&'prov self) -> T {
        self.provide_at_borrow()
    }
}

/// The index of the field that a temporary provider creates (`At<K>`).
#[doc(hidden)]
pub trait Creating {
    /// `At<K>`.
    type Field;
}

const PRECEDES<I: Index, K: Index>: bool = I::N < K::N;

/// Whether the field at index `Self` is before the field at index `K`, as an associated type: a
/// `gca!` call takes no projection.
#[doc(hidden)]
pub trait Precedes<K> {
    /// `Bool<true>` if it is before.
    type Found;
}

impl<I: Index, K: Index> Precedes<K> for I {
    type Found = Bool<{ gca!(PRECEDES::<I, K>) }>;
}

/// The sources of the fields iterated by a temporary provider `P`: only those of the fields created
/// before, whose subtrees start before the field it creates.
impl<'prov, T, P: Creating, S, Min: Precedes<P::Field>, Max> IterateTree<'prov, T, P>
    for Fields<S, Min, Max>
where
    Min::Found: IterateBefore<'prov, T, P, S>,
{
    const COUNT: usize = <Min::Found as IterateBefore<'prov, T, P, S>>::COUNT;

    #[inline]
    fn nth(provider: &'prov P, index: usize) -> Option<T> {
        <Min::Found as IterateBefore<'prov, T, P, S>>::nth(provider, index)
    }
}

/// Only the sources of the fields created before require their factories.
#[doc(hidden)]
pub trait IterateBefore<'prov, T, P, L> {
    /// Number of matching values.
    const COUNT: usize;
    /// Constructs the value at `index`, where `index < COUNT`.
    fn nth(provider: &'prov P, index: usize) -> Option<T>;
}

impl<'prov, T, P, L: IterateTree<'prov, T, P>> IterateBefore<'prov, T, P, L> for Bool<true> {
    const COUNT: usize = L::COUNT;

    #[inline]
    fn nth(provider: &'prov P, index: usize) -> Option<T> {
        L::nth(provider, index)
    }
}

impl<'prov, T, P, L> IterateBefore<'prov, T, P, L> for Bool<false> {
    const COUNT: usize = 0;

    #[inline]
    fn nth(_: &'prov P, _: usize) -> Option<T> {
        None
    }
}

/// A provider giving a reference to the scope `S` it was created in: the scope, and the temporary
/// providers creating the fields of a struct it creates. The scope injects itself this way.
#[doc(hidden)]
pub trait InScope<'prov, S> {
    /// The scope.
    fn scope(&'prov self) -> &'prov S;
}
