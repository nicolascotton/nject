//! The resolution of a dependency: one keyed dispatch, `Resolve`, from a request to its source or
//! to `Injectable`. A level of a dependency chain costs rustc two trait steps (`Resolve`, then
//! `Injectable`) wherever the value is created: by a provider, a scope, `init!`, or the temporary
//! provider creating the fields of a struct (see `crate::partial`). Deeper chains then stay within
//! the recursion limit.
//!
//! A request tells how it is written (`Request`): a field of an injectable (`Dep`), a factory input
//! written as a function of the borrow (`Input`), a request as it is written (`Written`), or a
//! request that a temporary provider forwards to the provider creating its struct (`Forward`). Its
//! key (`KeyOf`) is a type built from consts: the selected source and how it is given. A provider's
//! key comes from a marker type standing for its sources (`Sources`): the key's consts name neither
//! the provider's private types, which an associated type can't name, nor the generic params its
//! sources don't use, which generic code couldn't evaluate.

use crate::Injectable;
use crate::partial::HAS_LIFETIMES;
use crate::short::ProvideAtBorrow;
use crate::type_selection::{At, Bool, ExportTree, OfBorrow, ProvideAt, names_borrow};
use core::marker::{PhantomData, gca};

/// A field of an injectable, or a request through `Provider`: the type at the provider borrow.
pub struct Dep<T>(PhantomData<fn() -> T>);

/// A factory input of an injectable, as a function of the provider borrow `F` (see `OfBorrow`).
pub struct Input<F>(PhantomData<fn() -> F>);

/// A request as it is written, as a function of the provider borrow `F` (see `OfBorrow`): a field
/// created by a temporary provider, the factory inputs of that field and of the struct's own
/// values, and a type written with `'static`. Whether its type names the borrow tells how it is
/// given (see `Request::FIXED`).
pub struct Written<F>(PhantomData<fn() -> F>);

/// A request `R` that a temporary provider forwards to the provider creating its struct, for its
/// own borrow: a long reference is given for that borrow (see `crate::short`).
pub struct Forward<R>(PhantomData<fn() -> R>);

/// A request, at the borrow of `C` (`&'prov ()`).
#[doc(hidden)]
pub trait Request<C> {
    /// The requested type.
    type Value;
    /// Gets the sources of a temporary provider as written, among those not naming its borrow (see
    /// `ExportTree::FIXED_LAST`), which it only lends for its borrow: the type doesn't name it.
    const FIXED: bool;
    /// Gets a long reference for the borrow (see `crate::short`): the type names the borrow.
    const BORROW: bool;
    /// The type has lifetimes (see `crate::partial::HAS_LIFETIMES`): a temporary provider leaves
    /// such a value to the provider creating its struct, for a request as written.
    const LIFETIMES: bool;
}

impl<T, C> Request<C> for Dep<T> {
    type Value = T;
    const FIXED: bool = false;
    const BORROW: bool = false;
    const LIFETIMES: bool = HAS_LIFETIMES::<T>;
}

impl<F: OfBorrow<C>, C> Request<C> for Input<F> {
    type Value = F::Value;
    const FIXED: bool = false;
    // A reference for the borrow can't outlive it: a long reference is given for the borrow, which
    // a bound for every borrow (`for<'p>`) accepts.
    const BORROW: bool = names_borrow::<F, C>();
    const LIFETIMES: bool = HAS_LIFETIMES::<F::Value>;
}

impl<F: OfBorrow<C>, C> Request<C> for Written<F> {
    type Value = F::Value;
    const FIXED: bool = !names_borrow::<F, C>();
    const BORROW: bool = names_borrow::<F, C>();
    const LIFETIMES: bool = HAS_LIFETIMES::<F::Value>;
}

impl<R: Request<C>, C> Request<C> for Forward<R> {
    type Value = R::Value;
    const FIXED: bool = false;
    const BORROW: bool = true;
    const LIFETIMES: bool = R::LIFETIMES;
}

/// The source selected for a request: its number (`0` for none, see `ExportTree`), and whether it
/// is given with `ProvideAtBorrow` rather than `ProvideAt`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct Selection {
    pub number: usize,
    pub borrow: bool,
}

/// Selects the source of the request `R` among the sources `E` of a provider: the last one.
#[doc(hidden)]
pub const fn select<R: Request<C>, C, E: ExportTree<R::Value, C>>() -> Selection {
    let number = E::LAST;
    Selection {
        number,
        borrow: number != 0 && R::BORROW && E::BORROW,
    }
}

/// The selection of the sources of a provider, implemented by a marker type standing for them,
/// generic over the params they use only (see the module docs).
#[doc(hidden)]
pub trait Sources<R, C> {
    const SELECTION: Selection;
}

const FOUND<R, C, X: Sources<R, C>>: bool = X::SELECTION.number != 0;
const NUMBER<R, C, X: Sources<R, C>>: usize = X::SELECTION.number;
const BORROWED<R, C, X: Sources<R, C>>: bool = X::SELECTION.borrow;

/// The key of the selection of a marker of sources (see `KeyOf`).
#[doc(hidden)]
pub trait KeyFrom<R, C> {
    type K;
}

impl<R, C, X: Sources<R, C>> KeyFrom<R, C> for X {
    type K = (
        Bool<{ gca!(FOUND::<R, C, X>) }>,
        At<{ gca!(NUMBER::<R, C, X>) }>,
        Bool<{ gca!(BORROWED::<R, C, X>) }>,
        At<0>,
    );
}

/// The key of the request `R` to a provider, at the borrow of `C`: `(Bool<found>, At<N>,
/// Bool<borrow>, At<action>)`. With a source (`found`), `N` is its number, given with
/// `ProvideAtBorrow` if `borrow`, else with `ProvideAt`. Without, `action` is `0` to inject the
/// value with the provider; a temporary provider has others (see `Merge`).
#[doc(hidden)]
pub trait KeyOf<R, C> {
    type K;
}

/// Gives the request `R` as its key `K` tells (see `KeyOf`). A dependency goes through it, then
/// through `Injectable`.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot provide a dependency: `{R}`",
    label = "a dependency is not provided by `{Self}`",
    note = "`{Self}` can provide types marked `#[injectable]`, types given by its `#[provide]` attributes, and types exported (`#[export]`) by the modules it imports",
    note = "a `__NjectPartial…` provider creates a field of a struct: it gives what the struct gives with attributes on it and the sources of the fields before it, then what the provider creating the struct gives"
)]
pub trait Resolve<'p, R: Request<&'p ()>, K> {
    /// Gives the value.
    fn resolve(&'p self) -> R::Value;
}

// No source: the value injected with the provider.
impl<'p, P, R: Request<&'p ()>, N, B> Resolve<'p, R, (Bool<false>, N, B, At<0>)> for P
where
    R::Value: Injectable<'p, P>,
{
    #[inline(always)]
    fn resolve(&'p self) -> R::Value {
        <R::Value as Injectable<'p, P>>::inject(self)
    }
}

impl<'p, P, R: Request<&'p ()>, const N: usize, A>
    Resolve<'p, R, (Bool<true>, At<N>, Bool<false>, A)> for P
where
    P: ProvideAt<'p, R::Value, At<N>>,
{
    #[inline(always)]
    fn resolve(&'p self) -> R::Value {
        self.provide_at()
    }
}

impl<'p, P, R: Request<&'p ()>, const N: usize, A>
    Resolve<'p, R, (Bool<true>, At<N>, Bool<true>, A)> for P
where
    P: ProvideAtBorrow<'p, R::Value, At<N>>,
{
    #[inline(always)]
    fn resolve(&'p self) -> R::Value {
        self.provide_at_borrow()
    }
}

/// Gives the request `R` from `provider`.
#[doc(hidden)]
#[inline(always)]
pub fn resolve<'p, R, P>(provider: &'p P) -> R::Value
where
    R: Request<&'p ()>,
    P: KeyOf<R, &'p ()> + Resolve<'p, R, <P as KeyOf<R, &'p ()>>::K>,
{
    <P as Resolve<'p, R, <P as KeyOf<R, &'p ()>>::K>>::resolve(provider)
}

/// Calls the factory of an injectable with one of its inputs, for an input using the generic params
/// of the injectable. The factory is higher-ranked over the provider borrow: there, the input's
/// type (ex: `&'b Wrapper<T>`) needs no bound for them to outlive `'prov`, so the injectable can be
/// bound for every provider borrow (`for<'p>`, ex: in generic code) without being `'static`. Unlike
/// a provider's or a module's factory, an injectable's has no `&'prov self` implying it.
#[doc(hidden)]
#[inline(always)]
pub fn with_input<'p, P, F, V>(
    provider: &'p P,
    factory: impl for<'b> FnOnce(<F as OfBorrow<&'b ()>>::Value) -> V,
) -> V
where
    F: for<'b> OfBorrow<&'b ()>,
    P: KeyOf<Input<F>, &'p ()> + Resolve<'p, Input<F>, <P as KeyOf<Input<F>, &'p ()>>::K>,
{
    factory(resolve::<Input<F>, P>(provider))
}

/// `with_input`, for a request as written (see `Written`).
#[doc(hidden)]
#[inline(always)]
pub fn with_written<'p, P, F, V>(
    provider: &'p P,
    factory: impl for<'b> FnOnce(<F as OfBorrow<&'b ()>>::Value) -> V,
) -> V
where
    F: for<'b> OfBorrow<&'b ()>,
    P: KeyOf<Written<F>, &'p ()> + Resolve<'p, Written<F>, <P as KeyOf<Written<F>, &'p ()>>::K>,
{
    factory(resolve::<Written<F>, P>(provider))
}

/// The selection of the temporary provider creating the field at index `K` (`At<K>`) of a struct,
/// among the sources of the fields before it and the struct's own values: implemented by its slots
/// (see `crate::partial`), which, like the marker of a provider, stand for them.
#[doc(hidden)]
pub trait FieldSources<R, C, K> {
    const SELECTION: Selection;
}

const FIELD_FOUND<R, C, K, S: FieldSources<R, C, K>>: bool = S::SELECTION.number != 0;
const FIELD_NUMBER<R, C, K, S: FieldSources<R, C, K>>: usize = S::SELECTION.number;
const FIELD_BORROWED<R, C, K, S: FieldSources<R, C, K>>: bool = S::SELECTION.borrow;
const FIXED_OF<R: Request<C>, C>: bool = R::FIXED;
const OUTER_INJECTS<R: Request<C>, C>: bool = R::FIXED && R::LIFETIMES;

/// The key of the selection of a temporary provider among its own sources, with what it does
/// without one (see `Merge`): `(Bool<found>, At<N>, Bool<borrow>, Bool<fixed>,
/// Bool<outer_injects>)`.
#[doc(hidden)]
pub trait FieldKeyFrom<R, C, K> {
    type K;
}

impl<R: Request<C>, C, K, S: FieldSources<R, C, K>> FieldKeyFrom<R, C, K> for S {
    type K = (
        Bool<{ gca!(FIELD_FOUND::<R, C, K, S>) }>,
        At<{ gca!(FIELD_NUMBER::<R, C, K, S>) }>,
        Bool<{ gca!(FIELD_BORROWED::<R, C, K, S>) }>,
        Bool<{ gca!(FIXED_OF::<R, C>) }>,
        Bool<{ gca!(OUTER_INJECTS::<R, C>) }>,
    );
}

/// The key of a temporary provider (see `KeyOf`): its own source, else the action for the key `O`
/// of the provider creating its struct. `action` is `1` to forward the request to that provider for
/// the borrow of the temporary provider (`Forward`), `2` to ask it as written at its own borrow
/// (for a request not naming the borrow, see `Request::FIXED`), `3` to inject the value with it (a
/// type with lifetimes, see `Request::LIFETIMES`), and `0` to inject the value with the temporary
/// provider, so that its dependencies get the sources of the fields created before.
#[doc(hidden)]
pub trait Merge<O> {
    type K;
}

impl<N, B, X, Y, O> Merge<O> for (Bool<true>, N, B, X, Y) {
    type K = (Bool<true>, N, B, At<0>);
}

impl<N, B, X, Y, O: OuterKey> Merge<O> for (Bool<false>, N, B, X, Y)
where
    (O::Gives, X, Y): Action,
{
    type K = (
        Bool<false>,
        At<0>,
        Bool<false>,
        <(O::Gives, X, Y) as Action>::A,
    );
}

/// Whether the provider creating a struct gives a request from a source, by its key: its own, or,
/// for a temporary provider, the one it forwards the request to.
#[doc(hidden)]
pub trait OuterKey {
    type Gives;
}

impl<N, B, A> OuterKey for (Bool<true>, N, B, A) {
    type Gives = Bool<true>;
}

impl<N, B> OuterKey for (Bool<false>, N, B, At<0>) {
    type Gives = Bool<false>;
}

impl<N, B> OuterKey for (Bool<false>, N, B, At<1>) {
    type Gives = Bool<true>;
}

impl<N, B> OuterKey for (Bool<false>, N, B, At<2>) {
    type Gives = Bool<true>;
}

impl<N, B> OuterKey for (Bool<false>, N, B, At<3>) {
    type Gives = Bool<false>;
}

/// The action of a temporary provider without a source of its own (see `Merge`), by whether the
/// provider creating its struct gives the request, whether the request is as written, and whether
/// that provider injects it.
#[doc(hidden)]
pub trait Action {
    type A;
}

impl<Y> Action for (Bool<true>, Bool<false>, Y) {
    type A = At<1>;
}

impl<Y> Action for (Bool<true>, Bool<true>, Y) {
    type A = At<2>;
}

impl<X> Action for (Bool<false>, X, Bool<true>) {
    type A = At<3>;
}

impl<X> Action for (Bool<false>, X, Bool<false>) {
    type A = At<0>;
}
