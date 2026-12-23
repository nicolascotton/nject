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

use crate::resolve::{Bound, NoBound, Own, Request, Selection};
use crate::type_selection::{At, Bool, ExportTree, Last, LastBelow, OfBorrow, Test};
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

const impl<'prov, T, S: [const] LastBelow<T, &'prov ()>, Min, Max> LastBelow<T, &'prov ()>
    for Fields<S, Min, Max>
{
    fn last_below(bound: usize) -> Last {
        S::last_below(bound)
    }
}

// As in `ExportTree`: whole when all its fields are before the field created, else skipped when
// none is.
const impl<'prov, T, S, Min: Index, Max: Index, K: Index> LastBelow<T, Before<'prov, K>>
    for Fields<S, Min, Max>
where
    S: [const] LastBelow<T, &'prov ()> + [const] LastBelow<T, Before<'prov, K>>,
{
    fn last_below(bound: usize) -> Last {
        if <Ahead<Max, K> as Test>::IS {
            <S as LastBelow<T, &'prov ()>>::last_below(bound)
        } else if <Ahead<Min, K> as Test>::IS {
            <S as LastBelow<T, Before<'prov, K>>>::last_below(bound)
        } else {
            Last::NONE
        }
    }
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

/// The number of the last value of `T` given to the field at index `field`, numbered below `below`,
/// or `0`: of those not naming the provider borrow if `fixed` (see `ExportTree::FIXED_LAST`).
const fn last_value<T, C, S: Values<C>>(field: usize, fixed: bool, below: usize) -> usize {
    let id = type_info::of::<T>();
    let values = S::VALUES;
    let (mut i, mut last) = (0, 0);
    while i < values.len() {
        let (value, index, number, _, names_borrow) = values[i];
        if index <= field && number < below && value == id && !(fixed && names_borrow) {
            last = number;
        }
        i += 1;
    }
    last
}

/// The number of the last source of `T` given to the field at index `K`: the values of the struct
/// and of the fields before, which win, else the modules they import, in the tree `M`. `0` if none.
const fn last_before<T, C, CM, M: ExportTree<T, CM>, S: Values<C>, K: Index>() -> usize {
    let value = last_value::<T, C, S>(K::N, false, usize::MAX);
    if value != 0 { value } else { M::LAST }
}

/// `last_before`, among the sources that the field itself can get (see `ExportTree::FIXED_LAST`).
const fn fixed_last_before<T, C, CM, M: ExportTree<T, CM>, S: Values<C>, K: Index>() -> usize {
    let value = last_value::<T, C, S>(K::N, true, usize::MAX);
    if value != 0 { value } else { M::FIXED_LAST }
}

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
/// of `C`, and the modules of the tree `M` in the context `CM` (`Before<'prov, K>`), below the
/// bound of the request (see `crate::resolve::Bound`). A request as written (see `Request::FIXED`)
/// only gets the sources not naming the borrow of the temporary provider, which it only lends for
/// its borrow, as written: a long reference or a module has an impl for each (`ProvideAt`), the
/// other values one, `ProvideAtBorrow`. Another request gets them for the borrow.
const fn select_fields<R, C, CM, M, S, K, B>() -> Selection
where
    R: Request<C>,
    B: Bound<R::Value, C>,
    M: ExportTree<R::Value, CM> + [const] LastBelow<R::Value, CM>,
    S: Values<C>,
    K: Index,
{
    let number = match B::BELOW {
        usize::MAX => return select_fields_unbounded::<R, C, CM, M, S, K>(),
        below => match last_value::<R::Value, C, S>(K::N, R::FIXED, below) {
            0 => {
                let last = M::last_below(below);
                if R::FIXED { last.fixed } else { last.number }
            }
            value => value,
        },
    };
    selection::<R, C, S>(number)
}

/// `select_fields` without a bound.
const fn select_fields_unbounded<R, C, CM, M, S, K>() -> Selection
where
    R: Request<C>,
    M: ExportTree<R::Value, CM>,
    S: Values<C>,
    K: Index,
{
    let number = match R::FIXED {
        true => fixed_last_before::<R::Value, C, CM, M, S, K>(),
        false => last_before::<R::Value, C, CM, M, S, K>(),
    };
    selection::<R, C, S>(number)
}

/// The selection of the source number `number` of a temporary provider, given as written to a
/// request as written if it has an impl for it (see `as_written`).
const fn selection<R: Request<C>, C, S: Values<C>>(number: usize) -> Selection {
    Selection {
        number,
        borrow: number != 0 && !(R::FIXED && as_written::<C, S>(number)),
    }
}

/// `select_fields` among the modules `M`, implemented by the bound of the request (see
/// `crate::resolve::SelectBounded`).
#[doc(hidden)]
pub trait SelectFieldsBounded<R, C, CM, M, S, K> {
    const SELECTION: Selection;
}

impl<R, C, CM, M, S, K> SelectFieldsBounded<R, C, CM, M, S, K> for NoBound
where
    R: Request<C>,
    M: ExportTree<R::Value, CM>,
    S: Values<C>,
    K: Index,
{
    const SELECTION: Selection = select_fields_unbounded::<R, C, CM, M, S, K>();
}

impl<R, C, CM, M, S, K, F, P> SelectFieldsBounded<R, C, CM, M, S, K> for Own<F, P>
where
    R: Request<C>,
    Self: Bound<R::Value, C>,
    M: ExportTree<R::Value, CM> + const LastBelow<R::Value, CM>,
    S: Values<C>,
    K: Index,
{
    const SELECTION: Selection = select_fields::<R, C, CM, M, S, K, Self>();
}

/// Whether a type has a lifetime: a reference, or a lifetime arg, in it or in its type args, its
/// elements or the types it points to. Function pointers and trait objects are not looked into.
struct Walk<T, const N: usize>(PhantomData<fn() -> T>);
impl<T, const N: usize> Walk<T, N> {
    const HAS_LIFETIMES: Option<bool> = {
        // Reflection is restricted to const blocks. Save a cursor per pending branch, rather
        // than a TypeId per sibling: wide tuples and chains of unary wrappers use one slot.
        let mut stack = [(type_info::of::<T>(), 0); N];
        let mut len = 1;
        loop {
            if len == 0 {
                break Some(false);
            }
            len -= 1;
            let (id, mut i) = stack[len];
            let (child, more) = match id.info() {
                TypeKind::Reference => break Some(true),
                TypeKind::Tuple => {
                    let fields = id.fields(0);
                    if i == fields {
                        continue;
                    }
                    (id.field(0, i).type_id(), i + 1 < fields)
                }
                TypeKind::Array | TypeKind::Slice => (id.element_ty().unwrap(), false),
                TypeKind::Pointer => (id.points_to().unwrap(), false),
                _ => {
                    let generics = id.generics();
                    while i < generics.len()
                        && !matches!(&generics[i], Generic::Lifetime(_) | Generic::Type(_))
                    {
                        i += 1;
                    }
                    if i == generics.len() {
                        continue;
                    }
                    let Generic::Type(t) = &generics[i] else {
                        break Some(true);
                    };
                    (t.ty, i + 1 < generics.len())
                }
            };
            if more {
                if len + 1 == N {
                    break None;
                }
                stack[len] = (id, i + 1);
                len += 1;
            }
            stack[len] = (child, 0);
            len += 1;
        }
    };
}
impl<T, const N: usize> Test for Walk<T, N> {
    const IS: bool = Self::HAS_LIFETIMES.is_some();
}

// Use a small buffer for ordinary types. Only instantiate the next size when a traversal
// actually needs it. Branching at the type level avoids eager evaluation of a recursive const.
trait Doubled {
    const N: usize;
}
impl<const N: usize> Doubled for At<N> {
    const N: usize = N.saturating_mul(2);
}
struct Buffer<T, const N: usize, const DONE: bool>(PhantomData<fn() -> T>);
type Attempt<T, const N: usize> = Buffer<T, N, { gca!(<Walk<T, N> as Test>::IS) }>;
trait Scan {
    const FOUND: bool;
}
impl<T, const N: usize> Scan for Buffer<T, N, true> {
    const FOUND: bool = Walk::<T, N>::HAS_LIFETIMES.unwrap();
}
impl<T, const N: usize> Scan for Buffer<T, N, false>
where
    Attempt<T, { gca!(<At<N> as Doubled>::N) }>: Scan,
{
    const FOUND: bool = Attempt::<T, { gca!(<At<N> as Doubled>::N) }>::FOUND;
}

// Keep the bound on a dedicated marker. A blanket impl on T would force rustdoc to
// evaluate the generic constant for every type it documents, including unresolved types.
pub(crate) struct Type<T>(PhantomData<fn() -> T>);
pub(crate) trait Inspect {
    const FOUND: bool;
}
impl<T> Inspect for Type<T>
where
    Attempt<T, 16>: Scan,
{
    const FOUND: bool = Attempt::<T, 16>::FOUND;
}

/// Whether `I` is before `K`.
#[doc(hidden)]
pub struct Ahead<I, K>(PhantomData<fn() -> (I, K)>);
impl<I: Index, K: Index> Test for Ahead<I, K> {
    const IS: bool = I::N < K::N;
}

/// Whether the field at index `Self` is before the field at index `K`, as an associated type, which
/// the bounds of several impls name.
#[doc(hidden)]
pub trait Precedes<K> {
    /// `Bool<true>` if it is before.
    type Found;
}

impl<I: Index, K: Index> Precedes<K> for I {
    type Found = Bool<{ gca!(<Ahead<I, K> as Test>::IS) }>;
}

/// A provider giving a reference to the scope `S` it was created in: the scope, and the temporary
/// providers creating the fields of a struct it creates. The scope injects itself this way.
#[doc(hidden)]
pub trait InScope<'prov, S> {
    /// The scope.
    fn scope(&'prov self) -> &'prov S;
}
