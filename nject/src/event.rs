//! Events, and the functions subscribing to them: see `#[subscriber]`.
//!
//! A module lists its subscribers with `#[subscribe(..)]`, after those of the modules it forwards
//! (`#[export] #[import]`): its `Subscribers`. A provider's list is the lists of its imports, in
//! import order, then its own `#[subscribe]`s; a scope's adds its own imports after its provider's
//! (`Subscriptions`). The lists are types (`Nil`, `Sub`, `Both`), and the subscribers that a
//! struct lists itself are a `Group`, which a provider's list has once (`Dedup`).
//!
//! Publishing walks the list at compile time. The subscribers of other events are left out of it
//! (`Count`), and each subscriber's handler is created when its turn comes: the future holds the
//! provider, the event, the step of the subscriber running, and its future, if it is async, in the
//! storage of the list (`Machine`, `Storage`), as an `async` block would.
//!
//! The state and the output of a list are computed without the provider (`Steps`), then advanced
//! with it (`Run`, `RunNow`). A future whose type needed the provider's bounds couldn't be proven
//! `Send`: rustc checks an `async` body for every lifetime, without the relations between them.

use crate::type_selection::{Bool, Same, Test, same};
use crate::{Handler, Provider};
use core::any::TypeId;
use core::future::Future;
use core::marker::{PhantomData, PhantomPinned, gca};
use core::mem::{ManuallyDrop, MaybeUninit};
use core::pin::Pin;
use core::ptr;
use core::task::{Context, Poll};

/// The future publishing an event to its subscribers: created by the `publish` method of
/// providers and scopes. Available with the `messaging` feature.
///
/// Await it to run every subscriber, each in turn: a sync subscriber runs when its turn comes,
/// and an async one when the future is polled. Each subscriber's handler is created when its turn
/// comes. Run it with [`now`](Publishing::now) when every subscriber of the event is sync.
///
/// It is never `Unpin`: it is polled pinned, so that a publish polled can't run again with `now`.
///
/// Publishing gives `()`, or the first error of a subscriber that can fail (`Result<(), E>`),
/// after which the next ones don't run.
///
/// `L` is the list of subscribers, and `S` the state of the one running.
#[must_use = "subscribers run only when the publish is awaited, or run with `now()`"]
// The state first, after a marker taking no space: the future running is then where the publish
// is, which spares the compiler a register holding its address.
#[repr(C)]
pub struct Publishing<'prov, 'e, P, E, L, S> {
    /// The provider and the event, which every subscriber shares, first: Rust reports them first
    /// when the publish can't be sent between threads. It takes no space.
    shared: PhantomData<(&'prov P, &'e E)>,
    state: S,
    provider: &'prov P,
    event: &'e E,
    list: PhantomData<fn() -> L>,
    /// A publish is polled pinned, even when its subscribers are all sync: once polled, it can't
    /// be moved out of its pin to run them again with `now`.
    pinned: PhantomPinned,
}

impl<'prov, 'e, P, E, L, S> Publishing<'prov, 'e, P, E, L, S> {
    /// Runs every subscriber now, without an executor: they must all be sync. Like the future,
    /// it gives `()`, or the first error of a subscriber that can fail. A publish that was polled
    /// can't run with it: it is pinned.
    #[inline]
    pub fn now(self) -> <L as Steps<'prov, 'e, E>>::Output
    where
        L: RunNow<'prov, 'e, P, E>,
    {
        L::run(self.provider, self.event)
    }
}

impl<'prov, 'e, P, E, L> Future
    for Publishing<'prov, 'e, P, E, L, Machine<<L as Steps<'prov, 'e, E>>::State>>
where
    L: Run<'prov, 'e, P, E>,
{
    type Output = L::Output;

    #[inline]
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        // SAFETY: the storage is pinned with the future: it is never moved out of it.
        let this = unsafe { self.get_unchecked_mut() };
        let machine = &mut this.state;
        let mut step = Polling {
            at: machine.step,
            step: &mut machine.step,
        };
        // SAFETY: the step is that of the storage, which holds the future of the subscriber at
        // that step if it is running (see `Run::poll`): it started at 0, without a future, and
        // each poll writes the new step back, even when a subscriber panics (see `Polling`).
        unsafe {
            L::poll(
                machine.storage.as_mut_ptr(),
                &mut step.at,
                0,
                this.provider,
                this.event,
                cx,
            )
        }
    }
}

/// Publishes events of type `E`: implemented for the providers and scopes whose subscribers of `E`
/// they can create. Available with the `messaging` feature. Generic code can require it, and
/// publish with it (see [`PublishNow`] to run the subscribers without an executor):
///
/// ```rust
/// use nject::{Publish, module, provider, subscriber};
///
/// struct Signup;
///
/// #[subscriber]
/// fn welcome(_: &Signup, greeting: &'static str) -> Result<(), String> {
///     Err(format!("{greeting}: no mailer"))
/// }
///
/// #[module]
/// #[subscribe(welcome)]
/// struct Accounts;
///
/// #[provider]
/// #[provide(&'static str, "hello")]
/// struct App(#[import] Accounts);
///
/// // Publishes any event whose subscribers can fail with a `String`.
/// async fn publish<'p, P, E>(provider: &'p P, event: &E) -> Result<(), String>
/// where
///     P: for<'e> Publish<'p, 'e, E, Output = Result<(), String>>,
/// {
///     Publish::publish(provider, event).await
/// }
///
/// let app = App(Accounts);
/// let _future = publish(&app, &Signup); // Await it, or run it with your executor.
/// assert_eq!(app.publish(&Signup).now(), Err("hello: no mailer".to_owned()));
/// ```
pub trait Publish<'prov, 'e, E> {
    /// What publishing gives: `()`, or `Result<(), Error>` if a subscriber of `E` can fail.
    type Output;
    /// The future publishing an event: a [`Publishing`].
    type Future: Future<Output = Self::Output>;
    /// Publishes `event` to its subscribers, like the `publish` method of the provider.
    fn publish(&'prov self, event: &'e E) -> Self::Future;
}

impl<'prov, 'e, P, E> Publish<'prov, 'e, E> for P
where
    P: Subscriptions<E> + 'prov,
    P::List: Run<'prov, 'e, P, E>,
    E: 'e,
{
    type Output = <P::List as Steps<'prov, 'e, E>>::Output;
    type Future =
        Publishing<'prov, 'e, P, E, P::List, Machine<<P::List as Steps<'prov, 'e, E>>::State>>;

    #[inline]
    fn publish(&'prov self, event: &'e E) -> Self::Future {
        publish::<P, E, P::List>(self, event)
    }
}

/// Publishes events of type `E` now, without an executor: implemented for the providers and scopes
/// whose subscribers of `E` are all sync. Available with the `messaging` feature. Generic code
/// requires it to run a publish now, which the [`Future`](Publish::Future) of [`Publish`] can't:
///
/// ```rust
/// use nject::{PublishNow, module, provider, subscriber};
/// use std::cell::Cell;
///
/// struct Tick;
///
/// #[subscriber]
/// fn count(_: &Tick, ticks: &Cell<u8>) {
///     ticks.set(ticks.get() + 1);
/// }
///
/// #[module]
/// #[subscribe(count)]
/// struct Clock;
///
/// #[provider]
/// struct App(#[import] Clock, #[provide] Cell<u8>);
///
/// // Publishes, twice, any event whose subscribers are sync and can't fail.
/// fn twice<'p, P, E>(provider: &'p P, event: &E)
/// where
///     P: for<'e> PublishNow<'p, 'e, E, Output = ()>,
/// {
///     provider.publish_now(event);
///     provider.publish_now(event);
/// }
///
/// let app = App(Clock, Cell::new(0));
/// twice(&app, &Tick);
/// assert_eq!(app.1.get(), 2);
/// ```
pub trait PublishNow<'prov, 'e, E>: Publish<'prov, 'e, E> {
    /// Runs every subscriber of `event` now, like `publish(event).now()` on the provider: gives
    /// `()`, or the first error of a subscriber that can fail.
    fn publish_now(&'prov self, event: &'e E) -> Self::Output;
}

impl<'prov, 'e, P, E> PublishNow<'prov, 'e, E> for P
where
    P: Subscriptions<E> + 'prov,
    P::List: Run<'prov, 'e, P, E> + RunNow<'prov, 'e, P, E>,
    E: 'e,
{
    #[inline]
    fn publish_now(&'prov self, event: &'e E) -> Self::Output {
        <P::List as RunNow<'prov, 'e, P, E>>::run(self, event)
    }
}

/// Creates the future publishing `event` to the subscribers `L` of `provider`. Nothing runs, and
/// no handler is created, until it is polled.
#[doc(hidden)]
#[inline]
pub fn publish<'prov, 'e, P, E, L: Steps<'prov, 'e, E>>(
    provider: &'prov P,
    event: &'e E,
) -> Publishing<'prov, 'e, P, E, L, Machine<L::State>> {
    Publishing {
        shared: PhantomData,
        state: Machine::new(),
        provider,
        event,
        list: PhantomData,
        pinned: PhantomPinned,
    }
}

/// A subscriber: implemented by `#[subscriber]`, for the struct holding the dependencies of its
/// function, at `'static` (see `Handler`).
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a subscriber",
    label = "listed by `#[subscribe]`",
    note = "`#[subscribe(..)]` lists functions marked `#[subscriber]`"
)]
pub trait Subscription {
    /// The event it subscribes to.
    type Event;
    /// The struct, created by a provider borrowed for `'prov`: it implements
    /// `Handler<&Self::Event>`.
    type Handler<'prov>;
    /// Whether it is an `async fn`, whose handler gives a future.
    const ASYNC: bool;
}

/// The subscribers a module gives to the providers importing it: those of the modules it forwards
/// (`#[export] #[import]`), then its own (`#[subscribe]`).
///
/// The list is the same for every event `E`. The impls take it anyway: their bounds name it, so that
/// rustc checks them where an event is published, rather than reporting an invalid import again at
/// the module.
#[doc(hidden)]
pub trait Subscribers<E> {
    type List;
}

/// The subscribers of a provider or scope: those of its imports, in import order, then its own
/// (`#[subscribe]`). A scope's imports follow its provider's. See `Subscribers` for `E`.
#[doc(hidden)]
pub trait Subscriptions<E> {
    type List;
}

/// A list without subscribers.
#[doc(hidden)]
pub struct Nil;

/// A list of one subscriber.
#[doc(hidden)]
pub struct Sub<S>(PhantomData<fn() -> S>);

/// Two lists, the first running first.
#[doc(hidden)]
pub struct Both<A, B>(PhantomData<fn() -> (A, B)>);

/// Whether `S` subscribes to `E`.
#[doc(hidden)]
pub struct Subscribes<E, S>(PhantomData<fn() -> (E, S)>);
impl<E, S: Subscription> Test for Subscribes<E, S> {
    const IS: bool = same::<E, S::Event>();
}

/// The number of subscribers of `E` in a list.
#[doc(hidden)]
pub trait Count<E> {
    const COUNT: usize;
}

impl<E> Count<E> for Nil {
    const COUNT: usize = 0;
}

impl<E, S: Subscription> Count<E> for Sub<S> {
    const COUNT: usize = <Subscribes<E, S> as Test>::IS as usize;
}

impl<E, A: Count<E>, B: Count<E>> Count<E> for Both<A, B> {
    const COUNT: usize = A::COUNT + B::COUNT;
}

/// The subscribers that a module or provider lists itself (`#[subscribe]`): implemented by the
/// macros for a hidden struct, which a `Group` names.
#[doc(hidden)]
pub trait Events {
    /// The events of the subscribers, in order. It doesn't depend on the event published: rustc
    /// computes it once.
    const EVENTS: &'static [TypeId];
    /// The subscribers (`Sub`, `Both`).
    type List;
}

/// The event of the subscription `S`, for `Events::EVENTS`. Its bound reports the functions that
/// aren't subscribers where they are listed.
#[doc(hidden)]
pub const fn event_id<S: Subscription>() -> TypeId {
    core::mem::type_info::of::<S::Event>()
}

/// The type of a listed subscriber, for `distinct`: any type, so that a path that isn't a subscriber
/// is reported once, by `event_id`.
#[doc(hidden)]
pub const fn subscriber_id<S>() -> TypeId {
    core::mem::type_info::of::<S>()
}

/// Fails to compile, evaluated in a constant, if a module or provider lists a subscriber twice,
/// whichever paths name it: it would run twice for each event.
#[doc(hidden)]
pub const fn distinct(subscribers: &[TypeId]) {
    let mut i = 0;
    while i < subscribers.len() {
        let mut j = i + 1;
        while j < subscribers.len() {
            if subscribers[i] == subscribers[j] {
                panic!(
                    "a subscriber is listed twice, by different paths: it would run twice for each event"
                );
            }
            j += 1;
        }
        i += 1;
    }
}

/// The subscribers that a module or provider lists itself, which `K` gives (see `Events`).
///
/// A provider's list names each group, rather than its subscribers: rustc solves the bounds of a
/// publish over the type of the list, whose size would grow with the number of subscribers, and the
/// time to publish each event with it. Counting the subscribers of an event compares it with the
/// events of the group at once, and only the groups with subscribers of the event read their list.
#[doc(hidden)]
pub struct Group<K>(PhantomData<fn() -> K>);

/// The number of `event`s in `events`.
const fn count(events: &[TypeId], event: TypeId) -> usize {
    let (mut i, mut count) = (0, 0);
    while i < events.len() {
        if events[i] == event {
            count += 1;
        }
        i += 1;
    }
    count
}

impl<E, K: Events> Count<E> for Group<K> {
    const COUNT: usize = count(K::EVENTS, core::mem::type_info::of::<E>());
}

impl<'prov, 'e, E, K: Events<List: Steps<'prov, 'e, E>>> Steps<'prov, 'e, E> for Group<K> {
    type State = <K::List as Steps<'prov, 'e, E>>::State;
    type Output = <K::List as Steps<'prov, 'e, E>>::Output;
}

// SAFETY: that of its list.
unsafe impl<'prov, 'e, P, E, K: Events<List: Run<'prov, 'e, P, E>>> Run<'prov, 'e, P, E>
    for Group<K>
{
    #[inline(always)]
    unsafe fn poll(
        storage: *mut Self::State,
        step: &mut usize,
        base: usize,
        provider: &'prov P,
        event: &'e E,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Output> {
        // SAFETY: the same list (see `Run::poll`).
        unsafe { K::List::poll(storage, step, base, provider, event, cx) }
    }
}

impl<'prov, 'e, P, E, K: Events<List: RunNow<'prov, 'e, P, E>>> RunNow<'prov, 'e, P, E>
    for Group<K>
{
    #[inline(always)]
    fn run(provider: &'prov P, event: &'e E) -> Self::Output {
        K::List::run(provider, event)
    }
}

/// A list with each group once, at its first place: a module that several imports forward (ex:
/// `Shared`, forwarded by `Left` and `Right`), or that a provider imports twice, gives its
/// subscribers once. Its subscribers' dependencies come from the provider, not from the module, so
/// another place would run them again, with the same dependencies.
///
/// A provider's or scope's list is made of `Both`, `Group` and `Nil`: the subscribers of a group
/// are in its own list. Computed once for a provider: its lists are the same for every event.
#[doc(hidden)]
pub trait Dedup {
    type Output;
}

impl Dedup for Nil {
    type Output = Nil;
}

impl<K> Dedup for Group<K> {
    type Output = Group<K>;
}

impl<A: Dedup, B: Except<A>> Dedup for Both<A, B>
where
    B::Output: Dedup,
{
    type Output = Both<A::Output, <B::Output as Dedup>::Output>;
}

/// The list without the groups of `A`.
#[doc(hidden)]
pub trait Except<A> {
    type Output;
}

impl<L> Except<Nil> for L {
    type Output = L;
}

impl<L: WithoutGroup<K>, K> Except<Group<K>> for L {
    type Output = L::Output;
}

impl<L: Except<A>, A, B> Except<Both<A, B>> for L
where
    L::Output: Except<B>,
{
    type Output = <L::Output as Except<B>>::Output;
}

/// The list without `Group<K>`.
#[doc(hidden)]
pub trait WithoutGroup<K> {
    type Output;
}

impl<K> WithoutGroup<K> for Nil {
    type Output = Nil;
}

impl<K, A: WithoutGroup<K>, B: WithoutGroup<K>> WithoutGroup<K> for Both<A, B> {
    type Output = Both<A::Output, B::Output>;
}

impl<K, G> WithoutGroup<K> for Group<G>
where
    Bool<{ gca!(<Same<K, G> as Test>::IS) }>: KeepGroup<G>,
{
    type Output = <Bool<{ gca!(<Same<K, G> as Test>::IS) }> as KeepGroup<G>>::Output;
}

/// `Group<G>`, unless it is the group left out (`Bool<true>`).
#[doc(hidden)]
pub trait KeepGroup<G> {
    type Output;
}

impl<G> KeepGroup<G> for Bool<true> {
    type Output = Nil;
}

impl<G> KeepGroup<G> for Bool<false> {
    type Output = Group<G>;
}

/// Whether `L` has no subscriber of `E`.
#[doc(hidden)]
pub struct NoneOf<E, L>(PhantomData<fn() -> (E, L)>);
impl<E, L: Count<E>> Test for NoneOf<E, L> {
    const IS: bool = L::COUNT == 0;
}

/// Which sides of `Both<A, B>` have subscribers of `E`: a side without any is left out.
type Sides<E, A, B> = (
    Bool<{ gca!(<NoneOf<E, A> as Test>::IS) }>,
    Bool<{ gca!(<NoneOf<E, B> as Test>::IS) }>,
);

/// How a subscription runs when publishing `E`: whether it subscribes to `E`, and whether it is
/// async.
type Leaf<E, S> = (
    Bool<{ gca!(<Subscribes<E, S> as Test>::IS) }>,
    Bool<{ gca!(<S as Subscription>::ASYNC) }>,
);

/// What a subscriber returns: `()`, or `Result<(), E>` if it can fail.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "a subscriber returns `()` or `Result<(), E>`, not `{Self}`",
    label = "returned by a subscriber of this event"
)]
pub trait Outcome {
    /// The outcome of subscribers that all succeeded.
    fn ok() -> Self;
}

impl Outcome for () {
    #[inline(always)]
    fn ok() {}
}

impl<E> Outcome for Result<(), E> {
    #[inline(always)]
    fn ok() -> Self {
        Ok(())
    }
}

/// What publishing gives from the outcomes of two lists: a `Result` if either can fail.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "the subscribers of an event fail with different errors: `{Self}` and `{B}`",
    label = "published here",
    note = "publishing gives the first error: the subscribers of an event that can fail return the same `Result<(), E>`"
)]
pub trait Combine<B> {
    type Output: Outcome;
}

impl Combine<()> for () {
    type Output = ();
}

impl<E> Combine<Result<(), E>> for () {
    type Output = Result<(), E>;
}

impl<E> Combine<()> for Result<(), E> {
    type Output = Result<(), E>;
}

impl<E> Combine<Result<(), E>> for Result<(), E> {
    type Output = Result<(), E>;
}

/// Whether publishing stops after an outcome: with its error, as the outcome `O` of the list.
#[doc(hidden)]
pub trait Stop<O> {
    fn stop(self) -> Option<O>;
}

impl<O> Stop<O> for () {
    #[inline(always)]
    fn stop(self) -> Option<O> {
        None
    }
}

impl<E> Stop<Result<(), E>> for Result<(), E> {
    #[inline(always)]
    fn stop(self) -> Option<Self> {
        self.err().map(Err)
    }
}

/// The storage and the output of publishing `E` to the subscribers of a list: computed without the
/// provider (see the module docs).
#[doc(hidden)]
pub trait Steps<'prov, 'e, E> {
    /// Where the future of the async subscriber running is (see `Storage`).
    type State: Storage;
    type Output: Outcome;
}

/// Runs the subscribers of a list from a step (see `Storage`), creating each subscriber's handler
/// with `P` when its turn comes.
///
/// The steps are those of the publish, which every list advances itself, rather than a count of
/// its own: those of a list start at `base`, its first. Whenever a subscriber panics, the step
/// then tells which future the storage holds, so that dropping the publish drops that one.
///
/// # Safety
///
/// `poll` keeps the promise of its own safety section, which `Publishing` and `Machine` rely on:
/// the storage holds the future of the subscriber at `*step`, if it is async and running, and no
/// other, whenever `poll` returns or unwinds, and `*step` is `base + Storage::STEPS` once every
/// subscriber ran.
#[doc(hidden)]
pub unsafe trait Run<'prov, 'e, P, E>: Steps<'prov, 'e, E> {
    /// Runs the subscribers from `*step`, until one waits (`Pending`, `*step` being its step), or
    /// until all ran (`Ready`, `*step` being `base + Storage::STEPS`).
    ///
    /// # Safety
    ///
    /// `*step` is in `base..=base + Storage::STEPS`, and `storage` points to the storage of the
    /// list, valid and pinned: it holds the future of the subscriber whose step is `*step` if that
    /// subscriber is async and running, and no other. When it returns, or unwinds, it holds the
    /// future of the subscriber at the new step in the same way.
    unsafe fn poll(
        storage: *mut Self::State,
        step: &mut usize,
        base: usize,
        provider: &'prov P,
        event: &'e E,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Output>;
}

/// Runs every subscriber now, without an executor: they must all be sync.
#[doc(hidden)]
pub trait RunNow<'prov, 'e, P, E>: Steps<'prov, 'e, E> {
    fn run(provider: &'prov P, event: &'e E) -> Self::Output;
}

/// Where the futures of the async subscribers of a list run, one at a time, like the futures that
/// an `async` block awaits in turn.
///
/// A publish is at a step of its list: a sync subscriber has one, before it runs, and an async one
/// two, before it runs, and while its future runs, held in the storage. The steps of two lists
/// follow each other, and their futures share a place (`Either`). `STEPS` is the end of the list.
#[doc(hidden)]
pub trait Storage {
    /// The number of steps of the list.
    const STEPS: usize;

    /// Drops the future of the subscriber whose step is `step`, if it is running.
    ///
    /// # Safety
    ///
    /// `step` is less than `STEPS`, and `this` points to a storage holding the future of the
    /// subscriber at `step` if it is running (see `Run::poll`). The future isn't used after.
    unsafe fn drop_at(this: *mut Self, step: usize);
}

/// The storage of a list without subscribers of the event: it has no step.
#[doc(hidden)]
pub struct Skip;

impl Storage for Skip {
    const STEPS: usize = 0;
    #[inline(always)]
    unsafe fn drop_at(_: *mut Self, _: usize) {}
}

/// The storage of a sync subscriber: it has one step, before it runs, and holds nothing.
#[doc(hidden)]
pub struct Call;

impl Storage for Call {
    const STEPS: usize = 1;
    #[inline(always)]
    unsafe fn drop_at(_: *mut Self, _: usize) {}
}

/// The storage of an async subscriber, whose future is `F`: it has two steps, before it runs, and
/// while its future runs, held here.
#[doc(hidden)]
#[repr(transparent)]
pub struct Await<F>(MaybeUninit<F>);

impl<F> Storage for Await<F> {
    const STEPS: usize = 2;
    #[inline(always)]
    unsafe fn drop_at(this: *mut Self, step: usize) {
        if step == 1 {
            // SAFETY: while the subscriber runs, the storage holds its future (see `Storage`).
            unsafe { ptr::drop_in_place(this.cast::<F>()) }
        }
    }
}

/// The storage of two lists in sequence: the future of either, in the same place, since the second
/// starts once the first is done.
#[doc(hidden)]
#[repr(C)]
pub union Either<A, B> {
    first: ManuallyDrop<A>,
    second: ManuallyDrop<B>,
}

impl<A: Storage, B: Storage> Storage for Either<A, B> {
    const STEPS: usize = A::STEPS + B::STEPS;
    #[inline(always)]
    unsafe fn drop_at(this: *mut Self, step: usize) {
        // SAFETY: the fields of a `repr(C)` union are at its start, and the future is that of the
        // list whose steps include `step`.
        unsafe {
            if step < A::STEPS {
                A::drop_at(this.cast(), step);
            } else {
                B::drop_at(this.cast(), step - A::STEPS);
            }
        }
    }
}

/// The state of a publish: its step, and the storage of its list, which holds the future of the
/// subscriber running, if any (see `Storage`). Dropping it drops that future: the publish holds it
/// pinned, so its memory can't be freed before.
#[doc(hidden)]
#[repr(C)]
pub struct Machine<S: Storage> {
    storage: MaybeUninit<S>,
    step: usize,
}

impl<S: Storage> Machine<S> {
    #[inline(always)]
    fn new() -> Self {
        Self {
            step: 0,
            storage: MaybeUninit::uninit(),
        }
    }
}

impl<S: Storage> Drop for Machine<S> {
    #[inline]
    fn drop(&mut self) {
        if self.step < S::STEPS {
            // SAFETY: the storage holds the future of the subscriber at the step, if it is running
            // (see `Run::poll`), and nothing uses it after.
            unsafe { S::drop_at(self.storage.as_mut_ptr(), self.step) }
        }
    }
}

/// The step of a publish while it is polled, as a local: the compiler keeps it in a register,
/// rather than reading it back after each subscriber's future, which might have written it as far
/// as the compiler can tell. Written back to the publish when the poll returns, or when a
/// subscriber panics, so that dropping the publish drops the future running.
struct Polling<'a> {
    at: usize,
    step: &'a mut usize,
}

impl Drop for Polling<'_> {
    #[inline(always)]
    fn drop(&mut self) {
        *self.step = self.at;
    }
}

impl<'prov, 'e, E> Steps<'prov, 'e, E> for Nil {
    type State = Skip;
    type Output = ();
}

// SAFETY: it has no step, and holds no future.
unsafe impl<'prov, 'e, P, E> Run<'prov, 'e, P, E> for Nil {
    #[inline(always)]
    unsafe fn poll(
        _: *mut Skip,
        _: &mut usize,
        _: usize,
        _: &'prov P,
        _: &'e E,
        _: &mut Context<'_>,
    ) -> Poll<()> {
        Poll::Ready(())
    }
}

impl<'prov, 'e, P, E> RunNow<'prov, 'e, P, E> for Nil {
    #[inline(always)]
    fn run(_: &'prov P, _: &'e E) {}
}

impl<'prov, 'e, E, S: Subscription> Steps<'prov, 'e, E> for Sub<S>
where
    Leaf<E, S>: LeafSteps<'prov, 'e, E, S>,
{
    type State = <Leaf<E, S> as LeafSteps<'prov, 'e, E, S>>::State;
    type Output = <Leaf<E, S> as LeafSteps<'prov, 'e, E, S>>::Output;
}

// SAFETY: that of its leaf.
unsafe impl<'prov, 'e, P, E, S: Subscription> Run<'prov, 'e, P, E> for Sub<S>
where
    Leaf<E, S>: LeafRun<'prov, 'e, P, E, S>,
{
    #[inline(always)]
    unsafe fn poll(
        storage: *mut Self::State,
        step: &mut usize,
        base: usize,
        provider: &'prov P,
        event: &'e E,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Output> {
        // SAFETY: the same list (see `Run::poll`).
        unsafe {
            <Leaf<E, S> as LeafRun<'prov, 'e, P, E, S>>::poll(
                storage, step, base, provider, event, cx,
            )
        }
    }
}

impl<'prov, 'e, P, E, S: Subscription> RunNow<'prov, 'e, P, E> for Sub<S>
where
    Leaf<E, S>: LeafRunNow<'prov, 'e, P, E, S>,
{
    #[inline(always)]
    fn run(provider: &'prov P, event: &'e E) -> Self::Output {
        <Leaf<E, S> as LeafRunNow<'prov, 'e, P, E, S>>::run(provider, event)
    }
}

/// [`Steps`], for the subscription `S` (see `Leaf`).
#[doc(hidden)]
pub trait LeafSteps<'prov, 'e, E, S> {
    type State: Storage;
    type Output: Outcome;
}

/// [`Run`], for the subscription `S`.
///
/// # Safety
///
/// As for `Run`.
#[doc(hidden)]
pub unsafe trait LeafRun<'prov, 'e, P, E, S>: LeafSteps<'prov, 'e, E, S> {
    /// See `Run::poll`.
    ///
    /// # Safety
    ///
    /// See `Run::poll`.
    unsafe fn poll(
        storage: *mut Self::State,
        step: &mut usize,
        base: usize,
        provider: &'prov P,
        event: &'e E,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Output>;
}

/// [`RunNow`], for the subscription `S`: not implemented for an async subscriber.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{S}` is an async subscriber of the event: it can't run in `now()`",
    label = "a subscriber of this event is async",
    note = "await the publish to run async subscribers"
)]
pub trait LeafRunNow<'prov, 'e, P, E, S>: LeafSteps<'prov, 'e, E, S> {
    fn run(provider: &'prov P, event: &'e E) -> Self::Output;
}

// A subscriber of another event: no step.

impl<'prov, 'e, E, S, Async> LeafSteps<'prov, 'e, E, S> for (Bool<false>, Async) {
    type State = Skip;
    type Output = ();
}

// SAFETY: it has no step, and holds no future.
unsafe impl<'prov, 'e, P, E, S, Async> LeafRun<'prov, 'e, P, E, S> for (Bool<false>, Async) {
    #[inline(always)]
    unsafe fn poll(
        _: *mut Skip,
        _: &mut usize,
        _: usize,
        _: &'prov P,
        _: &'e E,
        _: &mut Context<'_>,
    ) -> Poll<()> {
        Poll::Ready(())
    }
}

impl<'prov, 'e, P, E, S, Async> LeafRunNow<'prov, 'e, P, E, S> for (Bool<false>, Async) {
    #[inline(always)]
    fn run(_: &'prov P, _: &'e E) {}
}

// A sync subscriber: one step, before it runs.

impl<'prov, 'e, E, S: Subscription> LeafSteps<'prov, 'e, E, S> for (Bool<true>, Bool<false>)
where
    E: 'e,
    S::Handler<'prov>: Handler<&'e E>,
    <S::Handler<'prov> as Handler<&'e E>>::Output: Outcome,
{
    type State = Call;
    type Output = <S::Handler<'prov> as Handler<&'e E>>::Output;
}

// SAFETY: it holds no future, and passes its one step before calling the subscriber.
unsafe impl<'prov, 'e, P, E, S: Subscription> LeafRun<'prov, 'e, P, E, S>
    for (Bool<true>, Bool<false>)
where
    E: 'e,
    P: Provider<'prov, S::Handler<'prov>>,
    S::Handler<'prov>: Handler<&'e E>,
    <S::Handler<'prov> as Handler<&'e E>>::Output: Outcome,
{
    #[inline]
    unsafe fn poll(
        _: *mut Call,
        step: &mut usize,
        base: usize,
        provider: &'prov P,
        event: &'e E,
        _: &mut Context<'_>,
    ) -> Poll<Self::Output> {
        if *step != base {
            // It ran.
            return Poll::Ready(Outcome::ok());
        }
        // The step first: if the subscriber panics, the publish doesn't run it again.
        *step = base + 1;
        Poll::Ready(provider.provide().handle(event))
    }
}

impl<'prov, 'e, P, E, S: Subscription> LeafRunNow<'prov, 'e, P, E, S> for (Bool<true>, Bool<false>)
where
    E: 'e,
    P: Provider<'prov, S::Handler<'prov>>,
    S::Handler<'prov>: Handler<&'e E>,
    <S::Handler<'prov> as Handler<&'e E>>::Output: Outcome,
{
    #[inline]
    fn run(provider: &'prov P, event: &'e E) -> Self::Output {
        provider.provide().handle(event)
    }
}

// An async subscriber: two steps, before it runs, and while its future runs.

impl<'prov, 'e, E, S: Subscription> LeafSteps<'prov, 'e, E, S> for (Bool<true>, Bool<true>)
where
    E: 'e,
    S::Handler<'prov>: Handler<&'e E>,
    <S::Handler<'prov> as Handler<&'e E>>::Output: Future,
    <<S::Handler<'prov> as Handler<&'e E>>::Output as Future>::Output: Outcome,
{
    type State = Await<<S::Handler<'prov> as Handler<&'e E>>::Output>;
    type Output = <<S::Handler<'prov> as Handler<&'e E>>::Output as Future>::Output;
}

// SAFETY: it writes the future, then its step, and passes that step before dropping it.
unsafe impl<'prov, 'e, P, E, S: Subscription> LeafRun<'prov, 'e, P, E, S>
    for (Bool<true>, Bool<true>)
where
    E: 'e,
    P: Provider<'prov, S::Handler<'prov>>,
    S::Handler<'prov>: Handler<&'e E>,
    <S::Handler<'prov> as Handler<&'e E>>::Output: Future,
    <<S::Handler<'prov> as Handler<&'e E>>::Output as Future>::Output: Outcome,
{
    #[inline]
    unsafe fn poll(
        storage: *mut Self::State,
        step: &mut usize,
        base: usize,
        provider: &'prov P,
        event: &'e E,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Output> {
        let future = storage.cast::<<S::Handler<'prov> as Handler<&'e E>>::Output>();
        if *step == base {
            // The handler, and its dependencies, are created when its turn comes.
            let handler: S::Handler<'prov> = provider.provide();
            // SAFETY: before the subscriber runs, the storage holds no future (see `Run::poll`).
            unsafe { future.write(handler.handle(event)) };
            *step = base + 1;
        }
        if *step != base + 1 {
            // Its future is done.
            return Poll::Ready(Outcome::ok());
        }
        // SAFETY: while the subscriber runs, the storage holds its future, pinned with the publish.
        let poll = unsafe { Pin::new_unchecked(&mut *future) }.poll(cx);
        if poll.is_ready() {
            // The step first: if dropping the future panics, the publish doesn't drop it again.
            *step = base + 2;
            // SAFETY: the future is done, and nothing uses it after.
            unsafe { ptr::drop_in_place(future) };
        }
        poll
    }
}

impl<'prov, 'e, E, A: Count<E>, B: Count<E>> Steps<'prov, 'e, E> for Both<A, B>
where
    Sides<E, A, B>: JoinSteps<'prov, 'e, E, A, B>,
{
    type State = <Sides<E, A, B> as JoinSteps<'prov, 'e, E, A, B>>::State;
    type Output = <Sides<E, A, B> as JoinSteps<'prov, 'e, E, A, B>>::Output;
}

// SAFETY: that of its join.
unsafe impl<'prov, 'e, P, E, A: Count<E>, B: Count<E>> Run<'prov, 'e, P, E> for Both<A, B>
where
    Sides<E, A, B>: JoinRun<'prov, 'e, P, E, A, B>,
{
    #[inline(always)]
    unsafe fn poll(
        storage: *mut Self::State,
        step: &mut usize,
        base: usize,
        provider: &'prov P,
        event: &'e E,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Output> {
        // SAFETY: the same list (see `Run::poll`).
        unsafe {
            <Sides<E, A, B> as JoinRun<'prov, 'e, P, E, A, B>>::poll(
                storage, step, base, provider, event, cx,
            )
        }
    }
}

impl<'prov, 'e, P, E, A: Count<E>, B: Count<E>> RunNow<'prov, 'e, P, E> for Both<A, B>
where
    Sides<E, A, B>: JoinRunNow<'prov, 'e, P, E, A, B>,
{
    #[inline(always)]
    fn run(provider: &'prov P, event: &'e E) -> Self::Output {
        <Sides<E, A, B> as JoinRunNow<'prov, 'e, P, E, A, B>>::run(provider, event)
    }
}

/// [`Steps`], for `Both<A, B>` (see `Sides`).
#[doc(hidden)]
pub trait JoinSteps<'prov, 'e, E, A, B> {
    type State: Storage;
    type Output: Outcome;
}

/// [`Run`], for `Both<A, B>`.
///
/// # Safety
///
/// As for `Run`.
#[doc(hidden)]
pub unsafe trait JoinRun<'prov, 'e, P, E, A, B>: JoinSteps<'prov, 'e, E, A, B> {
    /// See `Run::poll`.
    ///
    /// # Safety
    ///
    /// See `Run::poll`.
    unsafe fn poll(
        storage: *mut Self::State,
        step: &mut usize,
        base: usize,
        provider: &'prov P,
        event: &'e E,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Output>;
}

/// [`RunNow`], for `Both<A, B>`.
#[doc(hidden)]
pub trait JoinRunNow<'prov, 'e, P, E, A, B>: JoinSteps<'prov, 'e, E, A, B> {
    fn run(provider: &'prov P, event: &'e E) -> Self::Output;
}

// Both sides have subscribers: in sequence, the steps of the second after those of the first.

impl<'prov, 'e, E, A, B> JoinSteps<'prov, 'e, E, A, B> for (Bool<false>, Bool<false>)
where
    A: Steps<'prov, 'e, E>,
    B: Steps<'prov, 'e, E>,
    A::Output: Combine<B::Output>,
{
    type State = Either<A::State, B::State>;
    type Output = <A::Output as Combine<B::Output>>::Output;
}

// SAFETY: that of its lists, which advance the same step, the second's after the first's: an
// error ends both.
unsafe impl<'prov, 'e, P, E, A, B> JoinRun<'prov, 'e, P, E, A, B> for (Bool<false>, Bool<false>)
where
    A: Run<'prov, 'e, P, E>,
    B: Run<'prov, 'e, P, E>,
    A::Output: Combine<B::Output>,
    A::Output: Stop<<A::Output as Combine<B::Output>>::Output>,
    B::Output: Stop<<A::Output as Combine<B::Output>>::Output>,
{
    #[inline]
    unsafe fn poll(
        storage: *mut Self::State,
        step: &mut usize,
        base: usize,
        provider: &'prov P,
        event: &'e E,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Output> {
        // The first step of the second list, after those of the first.
        let second = base + <A::State as Storage>::STEPS;
        if *step < second {
            // SAFETY: a step of the first list, whose future the storage holds at its start (see
            // `Either`).
            let poll = unsafe { A::poll(storage.cast(), step, base, provider, event, cx) };
            let Poll::Ready(outcome) = poll else {
                return Poll::Pending;
            };
            if let Some(error) = outcome.stop() {
                *step = base + <Self::State as Storage>::STEPS;
                return Poll::Ready(error);
            }
        }
        // The first list is done (`*step` is `second`, or more): a step of the second, which
        // advances the same step, so that it tells which future runs even if a subscriber panics.
        // SAFETY: as for the first list.
        let poll = unsafe { B::poll(storage.cast(), step, second, provider, event, cx) };
        poll.map(|outcome| outcome.stop().unwrap_or_else(Outcome::ok))
    }
}

impl<'prov, 'e, P, E, A, B> JoinRunNow<'prov, 'e, P, E, A, B> for (Bool<false>, Bool<false>)
where
    A: RunNow<'prov, 'e, P, E>,
    B: RunNow<'prov, 'e, P, E>,
    A::Output: Combine<B::Output>,
    A::Output: Stop<<A::Output as Combine<B::Output>>::Output>,
    B::Output: Stop<<A::Output as Combine<B::Output>>::Output>,
{
    #[inline]
    fn run(provider: &'prov P, event: &'e E) -> Self::Output {
        if let Some(error) = A::run(provider, event).stop() {
            return error;
        }
        B::run(provider, event).stop().unwrap_or_else(Outcome::ok)
    }
}

// Only one side has subscribers: it alone.

impl<'prov, 'e, E, A, B: Steps<'prov, 'e, E>> JoinSteps<'prov, 'e, E, A, B>
    for (Bool<true>, Bool<false>)
{
    type State = B::State;
    type Output = B::Output;
}

// SAFETY: that of the second list, the only one.
unsafe impl<'prov, 'e, P, E, A, B: Run<'prov, 'e, P, E>> JoinRun<'prov, 'e, P, E, A, B>
    for (Bool<true>, Bool<false>)
{
    #[inline(always)]
    unsafe fn poll(
        storage: *mut Self::State,
        step: &mut usize,
        base: usize,
        provider: &'prov P,
        event: &'e E,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Output> {
        // SAFETY: the same list (see `Run::poll`).
        unsafe { B::poll(storage, step, base, provider, event, cx) }
    }
}

impl<'prov, 'e, P, E, A, B: RunNow<'prov, 'e, P, E>> JoinRunNow<'prov, 'e, P, E, A, B>
    for (Bool<true>, Bool<false>)
{
    #[inline(always)]
    fn run(provider: &'prov P, event: &'e E) -> Self::Output {
        B::run(provider, event)
    }
}

impl<'prov, 'e, E, A: Steps<'prov, 'e, E>, B> JoinSteps<'prov, 'e, E, A, B>
    for (Bool<false>, Bool<true>)
{
    type State = A::State;
    type Output = A::Output;
}

// SAFETY: that of the first list, the only one.
unsafe impl<'prov, 'e, P, E, A: Run<'prov, 'e, P, E>, B> JoinRun<'prov, 'e, P, E, A, B>
    for (Bool<false>, Bool<true>)
{
    #[inline(always)]
    unsafe fn poll(
        storage: *mut Self::State,
        step: &mut usize,
        base: usize,
        provider: &'prov P,
        event: &'e E,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Output> {
        // SAFETY: the same list (see `Run::poll`).
        unsafe { A::poll(storage, step, base, provider, event, cx) }
    }
}

impl<'prov, 'e, P, E, A: RunNow<'prov, 'e, P, E>, B> JoinRunNow<'prov, 'e, P, E, A, B>
    for (Bool<false>, Bool<true>)
{
    #[inline(always)]
    fn run(provider: &'prov P, event: &'e E) -> Self::Output {
        A::run(provider, event)
    }
}

// Neither side has subscribers: nothing to run.

impl<'prov, 'e, E, A, B> JoinSteps<'prov, 'e, E, A, B> for (Bool<true>, Bool<true>) {
    type State = Skip;
    type Output = ();
}

// SAFETY: it has no step, and holds no future.
unsafe impl<'prov, 'e, P, E, A, B> JoinRun<'prov, 'e, P, E, A, B> for (Bool<true>, Bool<true>) {
    #[inline(always)]
    unsafe fn poll(
        _: *mut Skip,
        _: &mut usize,
        _: usize,
        _: &'prov P,
        _: &'e E,
        _: &mut Context<'_>,
    ) -> Poll<()> {
        Poll::Ready(())
    }
}

impl<'prov, 'e, P, E, A, B> JoinRunNow<'prov, 'e, P, E, A, B> for (Bool<true>, Bool<true>) {
    #[inline(always)]
    fn run(_: &'prov P, _: &'e E) {}
}
