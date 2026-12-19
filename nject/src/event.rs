//! Events, and the functions subscribing to them: see `#[subscriber]`.
//!
//! A module lists its subscribers with `#[subscribe(..)]`, after those of the modules it forwards
//! (`#[export] #[import]`): its `Subscribers`. A provider's list is the lists of its imports, in
//! import order, then its own `#[subscribe]`s; a scope's adds its own imports after its provider's
//! (`Subscriptions`). The lists are types (`Nil`, `Sub`, `Both`), and the subscribers that a
//! struct lists itself are a `Group`.
//!
//! Publishing walks the list at compile time. The subscribers of other events are left out of it
//! (`Count`), and each subscriber's handler is created when its turn comes: the future holds the
//! provider, the event, and the state of the subscriber running (`Slot`, `Then`).
//!
//! The state and the output of a list are computed without the provider (`Steps`), then advanced
//! with it (`Run`, `RunNow`). A future whose type needed the provider's bounds couldn't be proven
//! `Send`: rustc checks an `async` body for every lifetime, without the relations between them.

use crate::type_selection::{Bool, same};
use crate::{Handler, Provider};
use core::any::TypeId;
use core::future::Future;
use core::marker::{PhantomData, gca};
use core::pin::Pin;
use core::task::{Context, Poll};

/// The future publishing an event to its subscribers: created by the `publish` method of
/// providers and scopes. Available with the `messaging` feature.
///
/// Await it to run every subscriber, each in turn: a sync subscriber runs when its turn comes,
/// and an async one when the future is polled. Each subscriber's handler is created when its turn
/// comes. Run it with [`now`](Publishing::now) when every subscriber of the event is sync.
///
/// Publishing gives `()`, or the first error of a subscriber that can fail (`Result<(), E>`),
/// after which the next ones don't run.
///
/// `L` is the list of subscribers, and `S` the state of the one running.
#[must_use = "subscribers run only when the publish is awaited, or run with `now()`"]
pub struct Publishing<'prov, 'e, P, E, L, S> {
    provider: &'prov P,
    event: &'e E,
    state: S,
    list: PhantomData<fn() -> L>,
}

impl<'prov, 'e, P, E, L, S> Publishing<'prov, 'e, P, E, L, S> {
    /// Runs every subscriber now, without an executor: they must all be sync. Like the future,
    /// it gives `()`, or the first error of a subscriber that can fail.
    #[inline]
    pub fn now(self) -> <L as Steps<'prov, 'e, E>>::Output
    where
        L: RunNow<'prov, 'e, P, E>,
    {
        L::run(self.provider, self.event)
    }
}

impl<'prov, 'e, P, E, L, S> Future for Publishing<'prov, 'e, P, E, L, S>
where
    L: Run<'prov, 'e, P, E, State = S>,
{
    type Output = L::Output;

    #[inline]
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        // SAFETY: the state is pinned with the future: it is never moved out of it.
        let this = unsafe { self.get_unchecked_mut() };
        let state = unsafe { Pin::new_unchecked(&mut this.state) };
        L::poll(state, this.provider, this.event, cx)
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
    type Future = Publishing<'prov, 'e, P, E, P::List, <P::List as Steps<'prov, 'e, E>>::State>;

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
) -> Publishing<'prov, 'e, P, E, L, L::State> {
    Publishing {
        provider,
        event,
        state: L::start(),
        list: PhantomData,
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

const SUBSCRIBES<E, S: Subscription>: bool = same::<E, S::Event>();
const IS_ASYNC<S: Subscription>: bool = S::ASYNC;

/// The number of subscribers of `E` in a list.
#[doc(hidden)]
pub trait Count<E> {
    const COUNT: usize;
}

impl<E> Count<E> for Nil {
    const COUNT: usize = 0;
}

impl<E, S: Subscription> Count<E> for Sub<S> {
    const COUNT: usize = SUBSCRIBES::<E, S> as usize;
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
    #[inline(always)]
    fn start() -> Self::State {
        K::List::start()
    }
}

impl<'prov, 'e, P, E, K: Events<List: Run<'prov, 'e, P, E>>> Run<'prov, 'e, P, E> for Group<K> {
    #[inline(always)]
    fn poll(
        state: Pin<&mut Self::State>,
        provider: &'prov P,
        event: &'e E,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Output> {
        K::List::poll(state, provider, event, cx)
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

const NONE<E, L: Count<E>>: bool = L::COUNT == 0;

/// Which sides of `Both<A, B>` have subscribers of `E`: a side without any is left out.
type Sides<E, A, B> = (Bool<{ gca!(NONE::<E, A>) }>, Bool<{ gca!(NONE::<E, B>) }>);

/// How a subscription runs when publishing `E`: whether it subscribes to `E`, and whether it is
/// async.
type Leaf<E, S> = (
    Bool<{ gca!(SUBSCRIBES::<E, S>) }>,
    Bool<{ gca!(IS_ASYNC::<S>) }>,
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

/// The state of publishing `E` to the subscribers of a list, and what it gives: computed without
/// the provider (see the module docs). Starting creates nothing.
#[doc(hidden)]
pub trait Steps<'prov, 'e, E> {
    type State;
    type Output: Outcome;
    fn start() -> Self::State;
}

/// Advances the state, creating each subscriber's handler with `P` when its turn comes.
#[doc(hidden)]
pub trait Run<'prov, 'e, P, E>: Steps<'prov, 'e, E> {
    fn poll(
        state: Pin<&mut Self::State>,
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

impl<'prov, 'e, E> Steps<'prov, 'e, E> for Nil {
    type State = ();
    type Output = ();
    #[inline(always)]
    fn start() {}
}

impl<'prov, 'e, P, E> Run<'prov, 'e, P, E> for Nil {
    #[inline(always)]
    fn poll(_: Pin<&mut ()>, _: &'prov P, _: &'e E, _: &mut Context<'_>) -> Poll<()> {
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
    #[inline(always)]
    fn start() -> Self::State {
        <Leaf<E, S> as LeafSteps<'prov, 'e, E, S>>::start()
    }
}

impl<'prov, 'e, P, E, S: Subscription> Run<'prov, 'e, P, E> for Sub<S>
where
    Leaf<E, S>: LeafRun<'prov, 'e, P, E, S>,
{
    #[inline(always)]
    fn poll(
        state: Pin<&mut Self::State>,
        provider: &'prov P,
        event: &'e E,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Output> {
        <Leaf<E, S> as LeafRun<'prov, 'e, P, E, S>>::poll(state, provider, event, cx)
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
    type State;
    type Output: Outcome;
    fn start() -> Self::State;
}

/// [`Run`], for the subscription `S`.
#[doc(hidden)]
pub trait LeafRun<'prov, 'e, P, E, S>: LeafSteps<'prov, 'e, E, S> {
    fn poll(
        state: Pin<&mut Self::State>,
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

// A subscriber of another event: nothing to run.

impl<'prov, 'e, E, S, Async> LeafSteps<'prov, 'e, E, S> for (Bool<false>, Async) {
    type State = ();
    type Output = ();
    #[inline(always)]
    fn start() {}
}

impl<'prov, 'e, P, E, S, Async> LeafRun<'prov, 'e, P, E, S> for (Bool<false>, Async) {
    #[inline(always)]
    fn poll(_: Pin<&mut ()>, _: &'prov P, _: &'e E, _: &mut Context<'_>) -> Poll<()> {
        Poll::Ready(())
    }
}

impl<'prov, 'e, P, E, S, Async> LeafRunNow<'prov, 'e, P, E, S> for (Bool<false>, Async) {
    #[inline(always)]
    fn run(_: &'prov P, _: &'e E) {}
}

// A sync subscriber: runs when its turn comes.

impl<'prov, 'e, S: Subscription> LeafSteps<'prov, 'e, S::Event, S> for (Bool<true>, Bool<false>)
where
    S::Event: 'e,
    S::Handler<'prov>: Handler<&'e S::Event>,
    <S::Handler<'prov> as Handler<&'e S::Event>>::Output: Outcome,
{
    /// Whether it ran.
    type State = bool;
    type Output = <S::Handler<'prov> as Handler<&'e S::Event>>::Output;
    #[inline(always)]
    fn start() -> bool {
        false
    }
}

impl<'prov, 'e, P, S: Subscription> LeafRun<'prov, 'e, P, S::Event, S> for (Bool<true>, Bool<false>)
where
    S::Event: 'e,
    P: Provider<'prov, S::Handler<'prov>>,
    S::Handler<'prov>: Handler<&'e S::Event>,
    <S::Handler<'prov> as Handler<&'e S::Event>>::Output: Outcome,
{
    #[inline]
    fn poll(
        mut ran: Pin<&mut bool>,
        provider: &'prov P,
        event: &'e S::Event,
        _: &mut Context<'_>,
    ) -> Poll<Self::Output> {
        if *ran {
            return Poll::Ready(Outcome::ok());
        }
        *ran = true;
        Poll::Ready(provider.provide().handle(event))
    }
}

impl<'prov, 'e, P, S: Subscription> LeafRunNow<'prov, 'e, P, S::Event, S>
    for (Bool<true>, Bool<false>)
where
    S::Event: 'e,
    P: Provider<'prov, S::Handler<'prov>>,
    S::Handler<'prov>: Handler<&'e S::Event>,
    <S::Handler<'prov> as Handler<&'e S::Event>>::Output: Outcome,
{
    #[inline]
    fn run(provider: &'prov P, event: &'e S::Event) -> Self::Output {
        provider.provide().handle(event)
    }
}

/// The turn of an async subscriber: not started, then running its handler's future, then done.
#[doc(hidden)]
pub enum Slot<F> {
    Idle,
    Running(F),
    Done,
}

impl<F> Slot<F> {
    /// The running future, pinned with the slot.
    #[inline(always)]
    fn running(self: Pin<&mut Self>) -> Option<Pin<&mut F>> {
        // SAFETY: the future is pinned with the slot: it is never moved out of it, only dropped in
        // place, by `Pin::set`.
        unsafe {
            match self.get_unchecked_mut() {
                Slot::Running(future) => Some(Pin::new_unchecked(future)),
                _ => None,
            }
        }
    }
}

// An async subscriber: its future runs when its turn comes.

impl<'prov, 'e, S: Subscription> LeafSteps<'prov, 'e, S::Event, S> for (Bool<true>, Bool<true>)
where
    S::Event: 'e,
    S::Handler<'prov>: Handler<&'e S::Event>,
    <S::Handler<'prov> as Handler<&'e S::Event>>::Output: Future,
    <<S::Handler<'prov> as Handler<&'e S::Event>>::Output as Future>::Output: Outcome,
{
    type State = Slot<<S::Handler<'prov> as Handler<&'e S::Event>>::Output>;
    type Output = <<S::Handler<'prov> as Handler<&'e S::Event>>::Output as Future>::Output;
    #[inline(always)]
    fn start() -> Self::State {
        Slot::Idle
    }
}

impl<'prov, 'e, P, S: Subscription> LeafRun<'prov, 'e, P, S::Event, S> for (Bool<true>, Bool<true>)
where
    S::Event: 'e,
    P: Provider<'prov, S::Handler<'prov>>,
    S::Handler<'prov>: Handler<&'e S::Event>,
    <S::Handler<'prov> as Handler<&'e S::Event>>::Output: Future,
    <<S::Handler<'prov> as Handler<&'e S::Event>>::Output as Future>::Output: Outcome,
{
    #[inline]
    fn poll(
        mut state: Pin<&mut Self::State>,
        provider: &'prov P,
        event: &'e S::Event,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Output> {
        if let Slot::Idle = *state {
            // The handler, and its dependencies, are created when its turn comes.
            let handler: S::Handler<'prov> = provider.provide();
            state.set(Slot::Running(handler.handle(event)));
        }
        let Some(running) = state.as_mut().running() else {
            return Poll::Ready(Outcome::ok());
        };
        let poll = running.poll(cx);
        if poll.is_ready() {
            state.set(Slot::Done);
        }
        poll
    }
}

/// Two lists in sequence: the first runs, then the second's state replaces it.
#[doc(hidden)]
pub enum Then<A, B> {
    First(A),
    Second(B),
    Done,
}

enum ThenMut<'a, A, B> {
    First(Pin<&'a mut A>),
    Second(Pin<&'a mut B>),
    Done,
}

impl<A, B> Then<A, B> {
    #[inline(always)]
    fn project(self: Pin<&mut Self>) -> ThenMut<'_, A, B> {
        // SAFETY: each side is pinned with the pair: it is never moved out of it, only dropped in
        // place, by `Pin::set`.
        unsafe {
            match self.get_unchecked_mut() {
                Then::First(a) => ThenMut::First(Pin::new_unchecked(a)),
                Then::Second(b) => ThenMut::Second(Pin::new_unchecked(b)),
                Then::Done => ThenMut::Done,
            }
        }
    }
}

impl<'prov, 'e, E, A: Count<E>, B: Count<E>> Steps<'prov, 'e, E> for Both<A, B>
where
    Sides<E, A, B>: JoinSteps<'prov, 'e, E, A, B>,
{
    type State = <Sides<E, A, B> as JoinSteps<'prov, 'e, E, A, B>>::State;
    type Output = <Sides<E, A, B> as JoinSteps<'prov, 'e, E, A, B>>::Output;
    #[inline(always)]
    fn start() -> Self::State {
        <Sides<E, A, B> as JoinSteps<'prov, 'e, E, A, B>>::start()
    }
}

impl<'prov, 'e, P, E, A: Count<E>, B: Count<E>> Run<'prov, 'e, P, E> for Both<A, B>
where
    Sides<E, A, B>: JoinRun<'prov, 'e, P, E, A, B>,
{
    #[inline(always)]
    fn poll(
        state: Pin<&mut Self::State>,
        provider: &'prov P,
        event: &'e E,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Output> {
        <Sides<E, A, B> as JoinRun<'prov, 'e, P, E, A, B>>::poll(state, provider, event, cx)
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
    type State;
    type Output: Outcome;
    fn start() -> Self::State;
}

/// [`Run`], for `Both<A, B>`.
#[doc(hidden)]
pub trait JoinRun<'prov, 'e, P, E, A, B>: JoinSteps<'prov, 'e, E, A, B> {
    fn poll(
        state: Pin<&mut Self::State>,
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

// Both sides have subscribers: in sequence.

impl<'prov, 'e, E, A, B> JoinSteps<'prov, 'e, E, A, B> for (Bool<false>, Bool<false>)
where
    A: Steps<'prov, 'e, E>,
    B: Steps<'prov, 'e, E>,
    A::Output: Combine<B::Output>,
{
    type State = Then<A::State, B::State>;
    type Output = <A::Output as Combine<B::Output>>::Output;
    #[inline(always)]
    fn start() -> Self::State {
        Then::First(A::start())
    }
}

impl<'prov, 'e, P, E, A, B> JoinRun<'prov, 'e, P, E, A, B> for (Bool<false>, Bool<false>)
where
    A: Run<'prov, 'e, P, E>,
    B: Run<'prov, 'e, P, E>,
    A::Output: Combine<B::Output>,
    A::Output: Stop<<A::Output as Combine<B::Output>>::Output>,
    B::Output: Stop<<A::Output as Combine<B::Output>>::Output>,
{
    #[inline]
    fn poll(
        mut state: Pin<&mut Self::State>,
        provider: &'prov P,
        event: &'e E,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Output> {
        loop {
            match state.as_mut().project() {
                ThenMut::First(a) => {
                    let Poll::Ready(outcome) = A::poll(a, provider, event, cx) else {
                        return Poll::Pending;
                    };
                    if let Some(error) = outcome.stop() {
                        state.set(Then::Done);
                        return Poll::Ready(error);
                    }
                    state.set(Then::Second(B::start()));
                }
                ThenMut::Second(b) => {
                    let Poll::Ready(outcome) = B::poll(b, provider, event, cx) else {
                        return Poll::Pending;
                    };
                    state.set(Then::Done);
                    return Poll::Ready(outcome.stop().unwrap_or_else(Outcome::ok));
                }
                ThenMut::Done => return Poll::Ready(Outcome::ok()),
            }
        }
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
    #[inline(always)]
    fn start() -> Self::State {
        B::start()
    }
}

impl<'prov, 'e, P, E, A, B: Run<'prov, 'e, P, E>> JoinRun<'prov, 'e, P, E, A, B>
    for (Bool<true>, Bool<false>)
{
    #[inline(always)]
    fn poll(
        state: Pin<&mut Self::State>,
        provider: &'prov P,
        event: &'e E,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Output> {
        B::poll(state, provider, event, cx)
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
    #[inline(always)]
    fn start() -> Self::State {
        A::start()
    }
}

impl<'prov, 'e, P, E, A: Run<'prov, 'e, P, E>, B> JoinRun<'prov, 'e, P, E, A, B>
    for (Bool<false>, Bool<true>)
{
    #[inline(always)]
    fn poll(
        state: Pin<&mut Self::State>,
        provider: &'prov P,
        event: &'e E,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Output> {
        A::poll(state, provider, event, cx)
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
    type State = ();
    type Output = ();
    #[inline(always)]
    fn start() {}
}

impl<'prov, 'e, P, E, A, B> JoinRun<'prov, 'e, P, E, A, B> for (Bool<true>, Bool<true>) {
    #[inline(always)]
    fn poll(_: Pin<&mut ()>, _: &'prov P, _: &'e E, _: &mut Context<'_>) -> Poll<()> {
        Poll::Ready(())
    }
}

impl<'prov, 'e, P, E, A, B> JoinRunNow<'prov, 'e, P, E, A, B> for (Bool<true>, Bool<true>) {
    #[inline(always)]
    fn run(_: &'prov P, _: &'e E) {}
}
