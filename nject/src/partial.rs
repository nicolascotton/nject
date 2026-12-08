//! The temporary provider creating a field of a struct after its sources (a provider's `#[import]`
//! and `#[provide]` fields, a module's `#[export]` fields, a scope's fields), or any field of a
//! struct giving values with its own attributes not using `self`: it gives these values and the
//! sources of the fields before it, else what the provider creating the struct gives (see
//! `crate::resolve::Merge`).
//!
//! The macros generate it per struct: it holds the provider creating the struct, a reference to the
//! slots of the source fields, filled as they are created, and the index of the field it creates
//! (`At<K>`). Its selection only considers the sources of the fields before, so one type serves
//! every field.

use crate::resolve::{Request, Selection};
use crate::type_selection::{At, Bool, ExportTree, IterateTree, OfBorrow};
use core::any::TypeId;
use core::marker::{PhantomData, gca};
use core::mem::type_info::{self, Generic, TypeKind};

/// The selection context of a temporary provider: the provider borrow, and the index of the field
/// it creates (`At<K>`).
pub struct Before<'prov, K>(PhantomData<&'prov ()>, PhantomData<fn() -> K>);

/// The sources `S` given by the fields at indexes `Min` to `Max` (`At<I>`) of a struct: a subtree
/// of its tree. A subtree whose fields are all before the field created is selected from as in a
/// provider (`&'prov ()`): rustc evaluates it once for all the fields after it. One whose fields
/// are all after is skipped. Only the subtrees around the field created depend on it: a selection
/// goes through a number of them that grows with the logarithm of the number of sources.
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
    const FIXED_LAST: usize = S::FIXED_LAST;
}

impl<'prov, T, S, Min: Precedes<K>, Max: Precedes<K>, K> ExportTree<T, Before<'prov, K>>
    for Fields<S, Min, Max>
where
    (Max::Found, Min::Found): SelectBefore<'prov, T, K, S>,
{
    const LAST: usize = <(Max::Found, Min::Found) as SelectBefore<'prov, T, K, S>>::LAST;
    const FIXED_LAST: usize =
        <(Max::Found, Min::Found) as SelectBefore<'prov, T, K, S>>::FIXED_LAST;
}

/// The last source of `T` in the subtree `S` of the fields before the field at index `K`, by
/// whether its last field, and its first field, are before it.
#[doc(hidden)]
pub trait SelectBefore<'prov, T, K, S> {
    /// The number of the source, or `0`.
    const LAST: usize;
    /// The number of the source a field can get (see `ExportTree::FIXED_LAST`), or `0`.
    const FIXED_LAST: usize;
}

impl<'prov, T, K, S: ExportTree<T, &'prov ()>, First> SelectBefore<'prov, T, K, S>
    for (Bool<true>, First)
{
    const LAST: usize = S::LAST;
    const FIXED_LAST: usize = S::FIXED_LAST;
}

impl<'prov, T, K, S> SelectBefore<'prov, T, K, S> for (Bool<false>, Bool<false>) {
    const LAST: usize = 0;
    const FIXED_LAST: usize = 0;
}

impl<'prov, T, K, S: ExportTree<T, Before<'prov, K>>> SelectBefore<'prov, T, K, S>
    for (Bool<false>, Bool<true>)
{
    const LAST: usize = S::LAST;
    const FIXED_LAST: usize = S::FIXED_LAST;
}

/// The values given by a struct with its own attributes and by its source fields (`#[provide]` and
/// `#[export]`), at the borrow of `C` (`&'prov ()`): their type, the index of the first field they
/// are given to (`0` for the struct's attributes, the index of their field plus one for the
/// fields), their number (see `At`), whether a request as written gets it with an impl of its own
/// (see `as_written`), and whether its type names the provider borrow, which such a request can't
/// get (see `ExportTree::FIXED_LAST`). The temporary provider selects from them in a single const,
/// for every field: one `ExportTree` per value and field would cost rustc a trait obligation and a
/// const for each.
#[doc(hidden)]
pub trait Values<C> {
    /// The values, in the order of their fields.
    const VALUES: &'static [(TypeId, usize, usize, bool, bool)];
}

/// The type of a value written as a function of the provider borrow `F` (see `OfBorrow`), at the
/// borrow of `C`.
#[doc(hidden)]
pub const fn value_id<F: OfBorrow<C>, C>() -> TypeId {
    type_info::of::<F::Value>()
}

/// The number of the last value of `T` given to the field at index `field`, or `0`: of those not
/// naming the provider borrow if `fixed` (see `ExportTree::FIXED_LAST`).
const fn last_value<T, C, S: Values<C>>(field: usize, fixed: bool) -> usize {
    let id = type_info::of::<T>();
    let values = S::VALUES;
    let (mut i, mut last) = (0, 0);
    while i < values.len() {
        let (value, index, number, _, names_borrow) = values[i];
        if index <= field && value == id && !(fixed && names_borrow) {
            last = number;
        }
        i += 1;
    }
    last
}

/// The number of the last source of `T` given to the field at index `K`: the values of the struct
/// and of the fields before, which win, else the modules they import, in the tree `M`. `0` if none.
const LAST_BEFORE<T, C, CM, M: ExportTree<T, CM>, S: Values<C>, K: Index>: usize = {
    let value = last_value::<T, C, S>(K::N, false);
    if value != 0 { value } else { M::LAST }
};

/// `LAST_BEFORE`, among the sources that the field itself can get (see `ExportTree::FIXED_LAST`).
const FIXED_LAST_BEFORE<T, C, CM, M: ExportTree<T, CM>, S: Values<C>, K: Index>: usize = {
    let value = last_value::<T, C, S>(K::N, true);
    if value != 0 { value } else { M::FIXED_LAST }
};

/// Whether the source number `number` of a temporary provider is given as written with `ProvideAt`
/// (see `AS_WRITTEN`).
const fn as_written<C, S: Values<C>>(number: usize) -> bool {
    let values = S::VALUES;
    let (mut i, mut as_written) = (0, true);
    while i < values.len() {
        let (_, _, value_number, long, _) = values[i];
        if value_number == number {
            as_written = long;
        }
        i += 1;
    }
    as_written
}

/// The selection of the temporary provider creating the field at index `K` (`At<K>`) of a struct,
/// for the request `R` (see `crate::resolve::FieldSources`): among the values of `S` at the borrow
/// of `C`, and the modules of the tree `M` in the context `CM` (`Before<'prov, K>`). A request as
/// written (see `Request::FIXED`) only gets the sources not naming the borrow of the temporary
/// provider, which it only lends for its borrow, as written: a long reference or a module has an
/// impl for each (`ProvideAt`), the other values one, `ProvideAtBorrow`. Another request gets them
/// for the borrow.
#[doc(hidden)]
pub const fn select_fields<R, C, CM, M, S, K>() -> Selection
where
    R: Request<C>,
    M: ExportTree<R::Value, CM>,
    S: Values<C>,
    K: Index,
{
    let number = match R::FIXED {
        true => FIXED_LAST_BEFORE::<R::Value, C, CM, M, S, K>,
        false => LAST_BEFORE::<R::Value, C, CM, M, S, K>,
    };
    Selection {
        number,
        borrow: number != 0 && !(R::FIXED && as_written::<C, S>(number)),
    }
}

/// Whether a type has a lifetime: a reference, or a lifetime arg, in it or in its type args, its
/// elements or the types it points to. Function pointers and trait objects are not looked into.
pub(crate) const HAS_LIFETIMES<T: ?Sized>: bool = {
    let mut stack: [Option<TypeId>; 128] = [None; 128];
    stack[0] = Some(type_info::of::<T>());
    let (mut len, mut found) = (1, false);
    while len > 0 && !found {
        len -= 1;
        let id = stack[len].unwrap();
        match id.info() {
            TypeKind::Reference => found = true,
            TypeKind::Tuple => {
                let mut i = 0;
                while i < id.fields(0) {
                    stack[len] = Some(id.field(0, i).type_id());
                    (len, i) = (len + 1, i + 1);
                }
            }
            TypeKind::Array | TypeKind::Slice => {
                stack[len] = id.element_ty();
                len += 1;
            }
            TypeKind::Pointer => {
                stack[len] = id.points_to();
                len += 1;
            }
            _ => {
                let generics = id.generics();
                let mut i = 0;
                while i < generics.len() {
                    match &generics[i] {
                        Generic::Lifetime(_) => found = true,
                        Generic::Type(t) => {
                            stack[len] = Some(t.ty);
                            len += 1;
                        }
                        _ => {}
                    }
                    i += 1;
                }
            }
        }
    }
    found
};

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
