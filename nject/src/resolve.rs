//! The resolution of a dependency: one keyed dispatch, `Resolve`, implemented by the value. Its key
//! selects a source, else the impl of the injectable itself: a level of a dependency chain costs
//! rustc one trait step wherever the value is created, by a provider, a scope, `init!`, or the
//! temporary provider creating the fields of a struct (see `crate::partial`). Deeper chains then
//! stay within the recursion limit.
//!
//! A request tells how it is written (`Request`): a field of an injectable (`Dep`), a factory input
//! written as a function of the borrow (`Input`), a request as it is written (`Written`), or a
//! request that a temporary provider forwards to the provider creating its struct (`Forward`). Its
//! key (`KeyOf`) is a type built from consts: the selected source and how it is given. A provider's
//! key comes from a marker type standing for its sources (`Sources`): the key's consts name neither
//! the provider's private types, which an associated type can't name, nor the generic params its
//! sources don't use, which generic code couldn't evaluate.

use crate::__private::RefInjectable;
use crate::partial::HAS_LIFETIMES;
use crate::short::ProvideAtBorrow;
use crate::type_selection::{
    At, Bool, ExportTree, LastBelow, Modules, OfBorrow, ProvideAt, names_borrow, same,
};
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

/// A factory input `R` of a source giving the type `F` (a function of the borrow, see `OfBorrow`),
/// at the position `P` among the sources of the provider (`Number`, or `InModule` for a module's
/// export): asking for the type it gives, it gets the previous source of that type, the last one
/// before that position (see `Bound`). A decorator then wraps the source it replaces, rather than
/// itself.
pub struct Previous<R, F, P>(PhantomData<fn() -> R>, PhantomData<fn() -> (F, P)>);

/// The position of a `#[provide]`, or of a temporary provider's value: its number (see `At`).
pub struct Number<const N: usize>;

/// The position of an export of the module `M`: the number of the module among the sources of the
/// provider, which a module doesn't know. The module itself gives the exports written before it
/// first (see `ExportInput`).
pub struct InModule<M>(PhantomData<fn() -> M>);

/// The bound of a request without a position: it gets the last source of its type.
pub struct NoBound;

/// The bound of `Previous`: the type `F` its source gives, at the position `P`.
pub struct Own<F, P>(PhantomData<fn() -> (F, P)>);

/// A request `R` made from the body of the `#[provide]` number `N` giving `F` (see
/// `crate::view::View`): for `F`, it gets the sources before that `#[provide]`, like `Previous`.
pub struct InView<R, F, const N: usize>(PhantomData<fn() -> R>, PhantomData<fn() -> F>);

/// The bound of `InView`: the bound `B` of the request, and the type `F` the body gives, at the
/// position `N`.
pub struct ViewBound<B, F, const N: usize>(PhantomData<fn() -> (B, F)>);

/// A request, at the borrow of `C` (`&'prov ()`).
#[doc(hidden)]
pub trait Request<C> {
    /// The requested type.
    type Value;
    /// The sources it can get, by their position (see `Bound`).
    type Bound;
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
    type Bound = NoBound;
    const FIXED: bool = false;
    const BORROW: bool = false;
    const LIFETIMES: bool = HAS_LIFETIMES::<T>;
}

impl<F: OfBorrow<C>, C> Request<C> for Input<F> {
    type Value = F::Value;
    type Bound = NoBound;
    const FIXED: bool = false;
    // A reference for the borrow can't outlive it: a long reference is given for the borrow, which
    // a bound for every borrow (`for<'p>`) accepts.
    const BORROW: bool = names_borrow::<F, C>();
    const LIFETIMES: bool = HAS_LIFETIMES::<F::Value>;
}

impl<F: OfBorrow<C>, C> Request<C> for Written<F> {
    type Value = F::Value;
    type Bound = NoBound;
    const FIXED: bool = !names_borrow::<F, C>();
    const BORROW: bool = names_borrow::<F, C>();
    const LIFETIMES: bool = HAS_LIFETIMES::<F::Value>;
}

// The position of a `Previous` request is among the sources of the temporary provider: the
// provider creating its struct gives the last source of the type.
impl<R: Request<C>, C> Request<C> for Forward<R> {
    type Value = R::Value;
    type Bound = NoBound;
    const FIXED: bool = false;
    const BORROW: bool = true;
    const LIFETIMES: bool = R::LIFETIMES;
}

impl<R: Request<C>, F, P, C> Request<C> for Previous<R, F, P> {
    type Value = R::Value;
    type Bound = Own<F, P>;
    const FIXED: bool = R::FIXED;
    const BORROW: bool = R::BORROW;
    const LIFETIMES: bool = R::LIFETIMES;
}

impl<R: Request<C>, F, C, const N: usize> Request<C> for InView<R, F, N> {
    type Value = R::Value;
    type Bound = ViewBound<R::Bound, F, N>;
    const FIXED: bool = R::FIXED;
    const BORROW: bool = R::BORROW;
    const LIFETIMES: bool = R::LIFETIMES;
}

/// The bound of the sources of a request (see `Request::Bound`) of type `V`, at the borrow of `C`,
/// among the sources of a provider whose imported modules are the tree `M`: the number below which
/// it gets the last source of its type, or `usize::MAX` for any.
#[doc(hidden)]
pub trait Bound<V, C, M> {
    const BELOW: usize;
}

impl<V, C, M> Bound<V, C, M> for NoBound {
    const BELOW: usize = usize::MAX;
}

// A factory input of another type gets the last source of its type.
impl<V, C, M, F: OfBorrow<C>, const N: usize> Bound<V, C, M> for Own<F, Number<N>> {
    const BELOW: usize = if same::<V, F::Value>() { N } else { usize::MAX };
}

// The sources of the modules imported before the module. Not found, it has no previous source.
impl<V, C, M: ExportTree<X, Modules>, F: OfBorrow<C>, X> Bound<V, C, M> for Own<F, InModule<X>> {
    const BELOW: usize = if same::<V, F::Value>() {
        M::LAST
    } else {
        usize::MAX
    };
}

// Both the bound of the request and that of the body: for the type the body gives, the sources
// before it.
impl<V, C, M, B: Bound<V, C, M>, F: OfBorrow<C>, const N: usize> Bound<V, C, M>
    for ViewBound<B, F, N>
{
    const BELOW: usize = {
        let own = if same::<V, F::Value>() { N } else { usize::MAX };
        if B::BELOW < own { B::BELOW } else { own }
    };
}

/// The source selected for a request: its number (`0` for none, see `ExportTree`), and whether it
/// is given with `ProvideAtBorrow` rather than `ProvideAt`.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct Selection {
    pub number: usize,
    pub borrow: bool,
}

/// The selection of the request `R` among the sources `E` of a provider, whose imported modules are
/// the tree `M` (see `select`), implemented by the bound of the request (see `Bound`): only a
/// request with a position requires `LastBelow` of the sources, which costs rustc a proof over the
/// whole tree. A trait rather than a function: the generated code can't name the const trait
/// `LastBelow` without the crate enabling `const_trait_impl`.
#[doc(hidden)]
pub trait SelectBounded<R, C, E, M> {
    const SELECTION: Selection;
}

impl<R: Request<C>, C, E: ExportTree<R::Value, C>, M> SelectBounded<R, C, E, M> for NoBound {
    const SELECTION: Selection = Selection {
        number: E::LAST,
        borrow: E::LAST != 0 && R::BORROW && E::BORROW,
    };
}

impl<R, C, E, M, F, P> SelectBounded<R, C, E, M> for Own<F, P>
where
    R: Request<C>,
    Self: Bound<R::Value, C, M>,
    E: ExportTree<R::Value, C> + const LastBelow<R::Value, C>,
{
    const SELECTION: Selection = select::<R, C, E, M, Self>();
}

impl<R, C, E, M, B, F, const N: usize> SelectBounded<R, C, E, M> for ViewBound<B, F, N>
where
    R: Request<C>,
    Self: Bound<R::Value, C, M>,
    E: ExportTree<R::Value, C> + const LastBelow<R::Value, C>,
{
    const SELECTION: Selection = select::<R, C, E, M, Self>();
}

/// Selects the source of the request `R` among the sources `E` of a provider, whose imported
/// modules are the tree `M`: the last one, below the bound `B` of the request (see `Bound`).
const fn select<R, C, E, M, B>() -> Selection
where
    R: Request<C>,
    B: Bound<R::Value, C, M>,
    E: ExportTree<R::Value, C> + [const] LastBelow<R::Value, C>,
{
    let (number, borrow) = match B::BELOW {
        usize::MAX => (E::LAST, E::BORROW),
        below => {
            let last = E::last_below(below);
            (last.number, last.borrow)
        }
    };
    Selection {
        number,
        borrow: number != 0 && R::BORROW && borrow,
    }
}

/// The export of a module selected for the factory input `R` of its export number `I`, which gives
/// `F` (a function of the borrow, see `OfBorrow`), at the borrow of `C`, implemented by the
/// module's export tree: asking for the type its export gives, the input gets the last export of
/// that type written before it in the module, else the source before the module (see `Previous`).
/// A trait rather than a function: see `SelectBounded`.
#[doc(hidden)]
pub trait ExportBefore<R, C, F, const I: usize> {
    /// The number of the export, or `0`.
    const NUMBER: usize;
}

impl<R: Request<C>, C, F: OfBorrow<C>, E, const I: usize> ExportBefore<R, C, F, I> for E
where
    E: const LastBelow<R::Value, C>,
{
    const NUMBER: usize = match same::<R::Value, F::Value>() {
        true => E::last_below(I).number,
        false => 0,
    };
}

const EXPORT_FOUND<R, C, F, E: ExportBefore<R, C, F, I>, const I: usize>: bool = E::NUMBER != 0;
const EXPORT_NUMBER<R, C, F, E: ExportBefore<R, C, F, I>, const I: usize>: usize = E::NUMBER;

/// The key of the selection of `ExportBefore`: `(Bool<found>, At<N>)`, for `ExportInput`.
#[doc(hidden)]
pub trait ExportKey<R, C, F, const I: usize> {
    type K;
}

impl<R, C, F, E: ExportBefore<R, C, F, I>, const I: usize> ExportKey<R, C, F, I> for E {
    type K = (
        Bool<{ gca!(EXPORT_FOUND::<R, C, F, E, I>) }>,
        At<{ gca!(EXPORT_NUMBER::<R, C, F, E, I>) }>,
    );
}

/// The factory input `R` of an export of the module `M`, given by its key (see `ExportKey`): from
/// an export of the module written before it, with the provider `P`, or from the provider. The
/// request made to the provider is a projection (`Request`), rather than a bound of the impl, so
/// that an input from the provider costs rustc no step more than a provider's.
#[doc(hidden)]
pub trait ExportInput<'p, M, P, R: Request<&'p ()>> {
    /// The request made to the provider: `R`, or none (`NoRequest`).
    type Request: Request<&'p ()>;
    /// Gives the value, from the value the provider gave for `Request`.
    fn value(
        module: &'p M,
        provider: &'p P,
        requested: <Self::Request as Request<&'p ()>>::Value,
    ) -> R::Value;
}

impl<'p, M, P, R: Request<&'p ()>, const N: usize> ExportInput<'p, M, P, R> for (Bool<true>, At<N>)
where
    M: RefInjectable<'p, At<N>, R::Value, P>,
{
    type Request = NoRequest;

    #[inline(always)]
    fn value(module: &'p M, provider: &'p P, _: Nothing) -> R::Value {
        module.inject(provider)
    }
}

impl<'p, M, P, R: Request<&'p ()>> ExportInput<'p, M, P, R> for (Bool<false>, At<0>) {
    type Request = R;

    #[inline(always)]
    fn value(_: &'p M, _: &'p P, requested: R::Value) -> R::Value {
        requested
    }
}

/// No request (see `ExportInput`): any provider gives it, as `Nothing`, a type that no source
/// gives.
pub struct NoRequest;

/// The value of `NoRequest`.
#[doc(hidden)]
pub struct Nothing;

impl<C> Request<C> for NoRequest {
    type Value = Nothing;
    type Bound = NoBound;
    const FIXED: bool = false;
    const BORROW: bool = false;
    const LIFETIMES: bool = false;
}

impl<'p, P, N, B> Resolve<'p, P, NoRequest, (Bool<false>, N, B, At<0>)> for Nothing {
    #[inline(always)]
    fn resolve(_: &'p P) -> Self {
        Nothing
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

/// The value of the request `R` (see `Request::Value`), given by the provider `P` as its key `K`
/// tells (see `KeyOf`): from a source, with the blanket impls below, or created by the injectable,
/// whose impl for the key `Inject` creates it. The value implements it rather than the provider:
/// the impl of an injectable is then the dispatch itself, and a dependency costs rustc one trait
/// step rather than two.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be provided by `{P}`",
    label = "`{Self}` is not provided by `{P}`",
    note = "`{P}` can provide types marked `#[injectable]`, types given by its `#[provide]` attributes, and types exported (`#[export]`) by the modules it imports",
    note = "`__NjectPartial…` and `View<P, …>` are generated providers: a `__NjectPartial…` provider creates a field of a struct, and gives what the struct gives with attributes on it and the sources of the fields before it, then what the provider creating the struct gives; a `View<P, …>` is `self` in a `#[provide]` body of `P`, and gets, for the type that `#[provide]` gives, the sources written before it"
)]
pub trait Resolve<'p, P, R, K>: Sized {
    /// Gives the value.
    fn resolve(provider: &'p P) -> Self;
}

/// The key of a request to a provider without a source for it (see `KeyOf`): the injectable
/// creates the value. Its impl of `Resolve` takes any key without a source and with this action.
pub type Inject = (Bool<false>, At<0>, Bool<false>, At<0>);

impl<'p, T, P, R, const N: usize, A> Resolve<'p, P, R, (Bool<true>, At<N>, Bool<false>, A)> for T
where
    P: ProvideAt<'p, T, At<N>>,
{
    #[inline(always)]
    fn resolve(provider: &'p P) -> T {
        provider.provide_at()
    }
}

impl<'p, T, P, R, const N: usize, A> Resolve<'p, P, R, (Bool<true>, At<N>, Bool<true>, A)> for T
where
    P: ProvideAtBorrow<'p, T, At<N>>,
{
    #[inline(always)]
    fn resolve(provider: &'p P) -> T {
        provider.provide_at_borrow()
    }
}

/// The key element of the export of a module listed in `init!` before the module `X` (see
/// `crate::init_context::ModulesBefore`): the listed modules aren't numbered.
pub struct ListedBefore<X>(PhantomData<fn() -> X>);

/// The last export of `T` of the modules listed in `init!` before the module `X`.
#[doc(hidden)]
pub trait ProvideListedBefore<'p, T, X> {
    fn provide_listed_before(&'p self) -> T;
}

/// `ProvideListedBefore`, with a long reference for the borrow (see `crate::short`).
#[doc(hidden)]
pub trait ProvideListedBeforeBorrow<'p, T, X> {
    fn provide_listed_before_borrow(&'p self) -> T;
}

impl<'p, T, P, R, X, A> Resolve<'p, P, R, (Bool<true>, ListedBefore<X>, Bool<false>, A)> for T
where
    P: ProvideListedBefore<'p, T, X>,
{
    #[inline(always)]
    fn resolve(provider: &'p P) -> T {
        provider.provide_listed_before()
    }
}

impl<'p, T, P, R, X, A> Resolve<'p, P, R, (Bool<true>, ListedBefore<X>, Bool<true>, A)> for T
where
    P: ProvideListedBeforeBorrow<'p, T, X>,
{
    #[inline(always)]
    fn resolve(provider: &'p P) -> T {
        provider.provide_listed_before_borrow()
    }
}

/// Gives the request `R` from `provider`.
#[doc(hidden)]
#[inline(always)]
pub fn resolve<'p, R, P>(provider: &'p P) -> R::Value
where
    R: Request<&'p ()>,
    P: KeyOf<R, &'p ()>,
    R::Value: Resolve<'p, P, R, <P as KeyOf<R, &'p ()>>::K>,
{
    <R::Value as Resolve<'p, P, R, <P as KeyOf<R, &'p ()>>::K>>::resolve(provider)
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
    P: KeyOf<Input<F>, &'p ()>,
    <F as OfBorrow<&'p ()>>::Value: Resolve<'p, P, Input<F>, <P as KeyOf<Input<F>, &'p ()>>::K>,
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
    P: KeyOf<Written<F>, &'p ()>,
    <F as OfBorrow<&'p ()>>::Value: Resolve<'p, P, Written<F>, <P as KeyOf<Written<F>, &'p ()>>::K>,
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

/// A temporary provider creating a field of a struct (see `crate::partial`), with the provider
/// creating the struct, borrowed for `'o`. Its actions without a source of its own (see `Merge`)
/// are blanket impls of `Resolve` for it: an impl per temporary provider for any value would break
/// the orphan rules.
#[doc(hidden)]
pub trait Partial<'o> {
    /// The provider creating the struct.
    type Outer: 'o;
    /// Gives `T` from the provider creating the struct for the request `R` and the key `K`, for
    /// the borrow of the temporary provider: a method of each temporary provider, whose type
    /// implies that the provider creating the struct outlives its borrow. The key is a param: rustc
    /// rejects the impls of a method bound on a projection of `Self::Outer`.
    fn forward<'p, T, R, K>(&'p self) -> T
    where
        T: Resolve<'p, Self::Outer, R, K>;
    /// The provider creating the struct, at its own borrow.
    fn outer(&self) -> &'o Self::Outer;
}

// Forwarded to the provider creating the struct, for the borrow of the temporary provider.
impl<'p, 'o, T, P: Partial<'o>, R: Request<&'p ()>, N, B>
    Resolve<'p, P, R, (Bool<false>, N, B, At<1>)> for T
where
    P::Outer: KeyOf<Forward<R>, &'p ()>,
    T: Resolve<'p, P::Outer, Forward<R>, <P::Outer as KeyOf<Forward<R>, &'p ()>>::K>,
{
    #[inline(always)]
    fn resolve(provider: &'p P) -> T {
        provider.forward::<T, Forward<R>, <P::Outer as KeyOf<Forward<R>, &'p ()>>::K>()
    }
}

// Asked as written to the provider creating the struct, at its own borrow: the request doesn't name
// the borrow of the temporary provider (see `Request::FIXED`).
impl<'p, 'o, T, P: Partial<'o>, R, N, B> Resolve<'p, P, R, (Bool<false>, N, B, At<2>)> for T
where
    P::Outer: KeyOf<Dep<T>, &'o ()>,
    T: Resolve<'o, P::Outer, Dep<T>, <P::Outer as KeyOf<Dep<T>, &'o ()>>::K>,
{
    #[inline(always)]
    fn resolve(provider: &'p P) -> T {
        T::resolve(provider.outer())
    }
}

// Injected with the provider creating the struct: a type with lifetimes, for a request as written,
// borrows it for them, which only it outlives.
impl<'p, 'o, T, P: Partial<'o>, R, N, B> Resolve<'p, P, R, (Bool<false>, N, B, At<3>)> for T
where
    T: Resolve<'o, P::Outer, Dep<T>, Inject>,
{
    #[inline(always)]
    fn resolve(provider: &'p P) -> T {
        T::resolve(provider.outer())
    }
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
