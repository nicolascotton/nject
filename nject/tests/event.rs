#![cfg(feature = "messaging")]

use nject::{Publish, handler, inject, injectable, module, provider, subscriber};
use std::cell::Cell;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

/// Runs a future to completion. The futures of these tests wait at most once at a time (see
/// `wait`), so polling them until they are ready doesn't spin.
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
    }
}

fn assert_send<T: Send>(value: T) -> T {
    value
}

/// Waits once: pending when first polled, after waking its task, then ready.
fn wait() -> impl Future<Output = ()> {
    struct WaitOnce(bool);
    impl Future for WaitOnce {
        type Output = ();
        fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
            if std::mem::replace(&mut self.0, true) {
                return Poll::Ready(());
            }
            context.waker().wake_by_ref();
            Poll::Pending
        }
    }
    WaitOnce(false)
}

/// What the subscribers did, in order.
#[derive(Default)]
struct Log(Mutex<Vec<String>>);

impl Log {
    fn record(&self, entry: impl Into<String>) {
        self.0.lock().unwrap().push(entry.into());
    }

    fn entries(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

/// A dependency recording when it is created.
#[inject(|log: &'a Log| { log.record("created"); Self(log) })]
struct Created<'a>(#[allow(dead_code)] &'a Log);

struct Index;

struct TodoCreated(&'static str);
struct TodoDeleted;

#[subscriber]
async fn log_created(event: &TodoCreated, log: &Log, _: Created<'_>) {
    log.record(format!("log {}", event.0));
}

#[subscriber]
fn audit_created(TodoCreated(title): &TodoCreated, log: &Log, _: Created<'_>) {
    log.record(format!("audit {title}"));
}

#[subscriber]
async fn log_deleted(_: &TodoDeleted, log: &Log) {
    log.record("log deleted");
}

#[subscriber]
async fn index_created(event: &TodoCreated, log: &Log, _: &Index, _: Created<'_>) {
    log.record(format!("index {}", event.0));
}

#[injectable]
#[module]
#[subscribe(log_created, audit_created, log_deleted)]
struct TodoModule;

#[injectable]
#[module]
#[subscribe(index_created)]
struct SearchModule;

#[provider]
#[scope(#[arg] &'scope Log)]
#[scope(#[import] TodoModule)]
#[scope(#[import] SearchModule)]
struct App(#[provide] Index);

#[test]
fn publishing_should_run_the_subscribers_of_the_imports_in_order_creating_each_on_its_turn() {
    let log = Log::default();
    let scope = App(Index).scope(&log);

    block_on(scope.publish(&TodoCreated("milk")));

    assert_eq!(
        log.entries(),
        [
            "created",
            "log milk",
            "created",
            "audit milk",
            "created",
            "index milk"
        ]
    );
}

#[test]
fn publishing_should_create_no_handler_until_the_future_is_polled() {
    let log = Log::default();
    let scope = App(Index).scope(&log);

    let publishing = scope.publish(&TodoCreated("milk"));
    assert!(log.entries().is_empty());

    block_on(publishing);
    assert_eq!(log.entries().len(), 6);
}

#[test]
fn publishing_should_run_only_the_subscribers_of_the_event() {
    let log = Log::default();
    let scope = App(Index).scope(&log);

    block_on(scope.publish(&TodoDeleted));

    assert_eq!(log.entries(), ["log deleted"]);
}

#[test]
fn publishing_an_event_without_subscribers_should_run_nothing() {
    let log = Log::default();
    let scope = App(Index).scope(&log);

    let () = block_on(scope.publish(&42_u8));
    let () = scope.publish(&42_u8).now();

    assert!(log.entries().is_empty());
}

#[test]
fn the_publishing_future_should_be_send_when_the_dependencies_are_sync() {
    let log = Log::default();
    let app = App(Index);
    let scope = app.scope(&log);

    block_on(assert_send(scope.publish(&TodoCreated("milk"))));

    assert_eq!(log.entries().len(), 6);
}

struct Renamed(&'static str);

#[subscriber]
fn audit_renamed(event: &Renamed, log: &Log) {
    log.record(format!("renamed {}", event.0));
}

#[subscriber]
fn count_renamed(_: &Renamed, count: &Cell<u8>) {
    count.set(count.get() + 1);
}

#[test]
fn now_should_run_sync_subscribers_without_an_executor() {
    #[module]
    #[subscribe(audit_renamed, count_renamed)]
    struct Renames;
    #[provider]
    struct Sync(#[import] Renames, #[provide] Log, #[provide] Cell<u8>);

    let provider = Sync(Renames, Log::default(), Cell::new(0));
    provider.publish(&Renamed("bread")).now();

    assert_eq!(provider.1.entries(), ["renamed bread"]);
    assert_eq!(provider.2.get(), 1);
}

#[test]
fn a_provider_should_run_its_own_subscribers_after_those_of_its_imports() {
    #[module]
    #[subscribe(audit_renamed)]
    struct Imported;
    #[subscriber]
    fn own(_: &Renamed, log: &Log) {
        log.record("own");
    }
    #[provider]
    #[subscribe(own)]
    struct Owner(#[import] Imported, #[provide] Log);

    let owner = Owner(Imported, Log::default());
    owner.publish(&Renamed("jam")).now();

    assert_eq!(owner.1.entries(), ["renamed jam", "own"]);
}

#[test]
fn a_scope_should_run_its_provider_imports_then_its_own_then_the_provider_subscribers() {
    #[module]
    #[subscribe(audit_renamed)]
    struct Root;
    #[injectable]
    #[module]
    #[subscribe(scoped)]
    struct Scoped;
    #[subscriber]
    fn scoped(_: &Renamed, log: &Log) {
        log.record("scope import");
    }
    #[subscriber]
    fn own(_: &Renamed, log: &Log) {
        log.record("provider");
    }
    #[provider]
    #[subscribe(own)]
    #[scope(#[arg] &'scope Log)]
    #[scope(#[import] Scoped)]
    struct Provider(#[import] Root);

    let log = Log::default();
    Provider(Root).scope(&log).publish(&Renamed("tea")).now();

    assert_eq!(log.entries(), ["renamed tea", "scope import", "provider"]);
}

#[test]
fn a_module_should_give_the_subscribers_of_its_imports_only_when_it_forwards_them() {
    #[module]
    #[subscribe(audit_renamed)]
    struct Forwarded;
    #[module]
    #[subscribe(count_renamed)]
    struct Kept;
    #[subscriber]
    fn own(_: &Renamed, log: &Log) {
        log.record("own");
    }
    #[module]
    #[subscribe(own)]
    struct Parent(
        #[import] Kept,
        #[import]
        #[export]
        Forwarded,
    );
    #[provider]
    struct Provider(#[import] Parent, #[provide] Log, #[provide] Cell<u8>);

    let provider = Provider(Parent(Kept, Forwarded), Log::default(), Cell::new(0));
    provider.publish(&Renamed("salt")).now();

    assert_eq!(provider.1.entries(), ["renamed salt", "own"]);
    assert_eq!(
        provider.2.get(),
        0,
        "the subscriber of a module that isn't forwarded"
    );
}

#[test]
fn a_module_that_several_imports_give_should_run_its_subscribers_once_at_its_first_place() {
    #[injectable]
    #[module]
    #[subscribe(audit_renamed)]
    struct Shared;
    #[module]
    struct Left(
        #[import]
        #[export]
        Shared,
    );
    #[subscriber]
    fn middle(_: &Renamed, log: &Log) {
        log.record("middle");
    }
    #[module]
    #[subscribe(middle)]
    struct Middle;
    #[module]
    struct Right(
        #[import]
        #[export]
        Shared,
    );
    // `Shared` through two imports, around another.
    #[provider]
    struct Diamond(
        #[import] Left,
        #[import] Middle,
        #[import] Right,
        #[provide] Log,
    );
    // `Shared` imported twice.
    #[provider]
    struct Twice(#[import] Shared, #[import] Shared, #[provide] Log);
    // `Shared` imported by the provider, and again by its scope.
    #[provider]
    #[scope(#[import] Shared)]
    struct Scoped(#[import] Shared, #[provide] Log);

    let diamond = Diamond(Left(Shared), Middle, Right(Shared), Log::default());
    diamond.publish(&Renamed("rice")).now();
    let twice = Twice(Shared, Shared, Log::default());
    twice.publish(&Renamed("rice")).now();
    let scoped = Scoped(Shared, Log::default());
    scoped.scope().publish(&Renamed("rice")).now();

    assert_eq!(diamond.3.entries(), ["renamed rice", "middle"]);
    assert_eq!(twice.2.entries(), ["renamed rice"]);
    assert_eq!(scoped.1.entries(), ["renamed rice"]);
}

#[test]
fn the_instances_of_a_generic_module_should_run_its_subscribers_once() {
    // Its subscribers aren't generic, and the provider creates their dependencies: each instance
    // would run them again, the same.
    #[module]
    #[subscribe(audit_renamed)]
    struct Repository<T>(std::marker::PhantomData<T>);
    #[provider]
    struct Provider(
        #[import] Repository<u8>,
        #[import] Repository<u16>,
        #[provide] Log,
    );

    let provider = Provider(
        Repository(std::marker::PhantomData),
        Repository(std::marker::PhantomData),
        Log::default(),
    );
    provider.publish(&Renamed("rice")).now();

    assert_eq!(provider.2.entries(), ["renamed rice"]);
}

#[test]
fn a_subscriber_should_get_the_dependencies_that_its_inject_attributes_give() {
    #[subscriber]
    fn tagged(event: &Renamed, log: &Log, #[inject("renamed to")] tag: &'static str) {
        log.record(format!("{tag} {}", event.0));
    }
    #[subscriber]
    async fn counted(
        _: &Renamed,
        log: &Log,
        #[inject(|log: &Log| log.entries().len())] before: usize,
    ) {
        log.record(format!("{before} before"));
    }
    #[subscriber]
    fn configured(_: &Renamed, #[cfg(not(test))] missing: &std::time::Duration, log: &Log) {
        log.record("configured");
    }
    #[module]
    #[subscribe(tagged, counted, configured)]
    struct Tagging;
    #[provider]
    struct Provider(#[import] Tagging, #[provide] Log);

    let provider = Provider(Tagging, Log::default());
    block_on(provider.publish(&Renamed("rye")));

    assert_eq!(
        provider.1.entries(),
        ["renamed to rye", "1 before", "configured"]
    );
}

#[test]
fn a_subscriber_without_dependencies_should_be_called_with_the_event() {
    struct Ping;
    #[subscriber]
    fn ping(_: &Ping) {}
    #[subscriber]
    async fn pong(_: &Ping) {}
    #[module]
    #[subscribe(ping, pong)]
    struct Pings;
    #[provider]
    struct Provider(#[import] Pings);

    block_on(Provider(Pings).publish(&Ping));
}

#[test]
fn a_subscriber_named_event_should_get_its_event() {
    struct Tick(&'static str);
    #[subscriber]
    fn event(event: &Tick, log: &Log) {
        log.record(event.0);
    }
    #[module]
    #[subscribe(event)]
    struct Clock;
    #[provider]
    struct Provider(#[import] Clock, #[provide] Log);

    let provider = Provider(Clock, Log::default());
    provider.publish(&Tick("tick")).now();

    assert_eq!(provider.1.entries(), ["tick"]);
}

#[test]
#[allow(elided_lifetimes_in_paths)]
fn a_sync_subscriber_should_accept_lifetimes_hidden_in_paths() {
    #[subscriber]
    fn hidden(event: &Renamed, _: Created) {
        let _ = event;
    }
    #[module]
    #[subscribe(hidden)]
    struct Hidden;
    #[provider]
    struct Provider(#[import] Hidden, #[provide] Log);

    let provider = Provider(Hidden, Log::default());
    provider.publish(&Renamed("oil")).now();

    assert_eq!(provider.1.entries(), ["created"]);
}

mod failures {
    use super::*;

    #[derive(Debug, PartialEq)]
    pub struct Failed(pub &'static str);

    pub struct Order(pub bool);

    #[subscriber]
    fn first(_: &Order, log: &Log) {
        log.record("first");
    }

    #[subscriber]
    async fn check(order: &Order, log: &Log) -> Result<(), Failed> {
        log.record("check");
        if order.0 {
            Ok(())
        } else {
            Err(Failed("check"))
        }
    }

    #[subscriber]
    fn last(_: &Order, log: &Log) -> Result<(), Failed> {
        log.record("last");
        Ok(())
    }

    #[module]
    #[subscribe(first, check, last)]
    pub struct Orders;

    #[provider]
    pub struct Provider(#[import] pub Orders, #[provide] pub Log);
}

#[test]
fn publishing_should_give_ok_when_every_subscriber_succeeds() {
    let provider = failures::Provider(failures::Orders, Log::default());

    let outcome = block_on(provider.publish(&failures::Order(true)));

    assert_eq!(outcome, Ok(()));
    assert_eq!(provider.1.entries(), ["first", "check", "last"]);
}

#[test]
fn publishing_should_stop_at_the_first_error() {
    let provider = failures::Provider(failures::Orders, Log::default());

    let outcome = block_on(provider.publish(&failures::Order(false)));

    assert_eq!(outcome, Err(failures::Failed("check")));
    assert_eq!(provider.1.entries(), ["first", "check"]);
}

#[test]
fn now_should_stop_at_the_first_error() {
    struct Pay;
    #[derive(Debug, PartialEq)]
    struct Declined;
    #[subscriber]
    fn decline(_: &Pay) -> Result<(), Declined> {
        Err(Declined)
    }
    #[subscriber]
    fn after(_: &Pay, log: &Log) {
        log.record("after");
    }
    #[module]
    #[subscribe(decline, after)]
    struct Payments;
    #[provider]
    struct Provider(#[import] Payments, #[provide] Log);

    let provider = Provider(Payments, Log::default());

    assert_eq!(provider.publish(&Pay).now(), Err(Declined));
    assert!(provider.1.entries().is_empty());
}

mod waiting {
    use super::*;

    #[derive(Debug, PartialEq)]
    pub struct Failed;

    /// An event whose subscriber `failing` fails if `0` is `true`.
    pub struct Step(pub bool);

    #[subscriber]
    fn before(_: &Step, log: &Log) -> Result<(), Failed> {
        log.record("before");
        Ok(())
    }

    #[subscriber]
    async fn slow(_: &Step, log: &Log) -> Result<(), Failed> {
        log.record("slow starts");
        wait().await;
        log.record("slow ends");
        Ok(())
    }

    #[subscriber]
    fn between(_: &Step, log: &Log) -> Result<(), Failed> {
        log.record("between");
        Ok(())
    }

    #[subscriber]
    async fn failing(step: &Step, log: &Log) -> Result<(), Failed> {
        log.record("failing starts");
        wait().await;
        log.record("failing ends");
        if step.0 { Err(Failed) } else { Ok(()) }
    }

    #[subscriber]
    fn after(_: &Step, log: &Log) -> Result<(), Failed> {
        log.record("after");
        Ok(())
    }

    pub struct Held;

    /// Records when it is dropped.
    struct Guard<'a>(&'a Log);

    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            self.0.record("dropped");
        }
    }

    #[subscriber]
    async fn hold(_: &Held, log: &Log) {
        let _guard = Guard(log);
        wait().await;
        log.record("released");
    }

    #[subscriber]
    fn next(_: &Held, log: &Log) {
        log.record("next");
    }

    pub struct Boom;

    /// A dependency held by value, recording when it is dropped.
    #[injectable]
    pub struct Tracked<'a>(&'a Log);

    impl Drop for Tracked<'_> {
        fn drop(&mut self) {
            self.0.record("dropped");
        }
    }

    #[subscriber]
    fn before_boom(_: &Boom, log: &Log) {
        log.record("before");
    }

    #[subscriber]
    async fn boom(_: &Boom, tracked: Tracked<'_>) {
        wait().await;
        let _tracked = tracked;
        panic!("boom");
    }

    #[module]
    #[subscribe(before, slow, hold, before_boom)]
    pub struct First;

    #[module]
    #[subscribe(between, failing, after, next, boom)]
    pub struct Second;

    #[provider]
    pub struct Provider(
        #[import] pub First,
        #[import] pub Second,
        #[provide] pub Log,
    );

    pub fn provider() -> Provider {
        Provider(First, Second, Log::default())
    }
}

#[test]
fn publishing_should_resume_the_subscribers_that_wait_running_each_once() {
    let provider = waiting::provider();
    let mut publishing = pin!(provider.publish(&waiting::Step(false)));
    let mut context = Context::from_waker(Waker::noop());

    assert!(publishing.as_mut().poll(&mut context).is_pending());
    assert_eq!(provider.2.entries(), ["before", "slow starts"]);

    assert!(publishing.as_mut().poll(&mut context).is_pending());
    assert_eq!(
        provider.2.entries(),
        [
            "before",
            "slow starts",
            "slow ends",
            "between",
            "failing starts"
        ]
    );

    assert_eq!(publishing.as_mut().poll(&mut context), Poll::Ready(Ok(())));
    assert_eq!(
        provider.2.entries(),
        [
            "before",
            "slow starts",
            "slow ends",
            "between",
            "failing starts",
            "failing ends",
            "after"
        ]
    );
}

#[test]
fn publishing_should_stop_at_an_error_given_after_waiting() {
    let provider = waiting::provider();

    let outcome = block_on(provider.publish(&waiting::Step(true)));

    assert_eq!(outcome, Err(waiting::Failed));
    assert_eq!(
        provider.2.entries(),
        [
            "before",
            "slow starts",
            "slow ends",
            "between",
            "failing starts",
            "failing ends"
        ]
    );
}

#[test]
fn dropping_a_publish_should_drop_the_future_of_the_subscriber_waiting() {
    let provider = waiting::provider();
    let mut context = Context::from_waker(Waker::noop());
    {
        let mut publishing = pin!(provider.publish(&waiting::Held));
        assert!(publishing.as_mut().poll(&mut context).is_pending());
    }

    assert_eq!(provider.2.entries(), ["dropped"]);
}

#[test]
fn dropping_a_publish_whose_subscriber_panicked_should_drop_its_future_once() {
    let provider = waiting::provider();
    let mut context = Context::from_waker(Waker::noop());
    {
        let mut publishing = pin!(provider.publish(&waiting::Boom));
        assert!(publishing.as_mut().poll(&mut context).is_pending());
        let polled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            publishing.as_mut().poll(&mut context)
        }));
        assert!(polled.is_err());
    }

    assert_eq!(provider.2.entries(), ["before", "dropped"]);
}

mod panicking_after_waiting {
    use super::*;
    use nject::__private::Subscription;
    use nject::Handler;

    pub struct Crash;

    #[subscriber]
    async fn first(_: &Crash, log: &Log) {
        log.record("first");
    }

    /// The future of a subscriber, which checks when dropped that it is the one dropped: dropped
    /// in place of another subscriber's, or twice, it panics, whatever the layout of the futures.
    #[repr(C)]
    pub struct Checked<'a, const TAG: u8> {
        /// First, so that it is at the same place in every future.
        tag: u8,
        polled: bool,
        log: &'a Log,
    }

    const DROPPED: u8 = 0;
    const WAITS: u8 = 1;
    const PANICS: u8 = 2;

    impl<const TAG: u8> Future for Checked<'_, TAG> {
        type Output = ();
        fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
            if TAG == PANICS {
                panic!("panics");
            }
            if !std::mem::replace(&mut self.polled, true) {
                context.waker().wake_by_ref();
                return Poll::Pending;
            }
            self.log.record("waits ends");
            Poll::Ready(())
        }
    }

    impl<const TAG: u8> Drop for Checked<'_, TAG> {
        fn drop(&mut self) {
            assert_eq!(
                self.tag, TAG,
                "a subscriber's future was dropped in place of another's, or twice"
            );
            self.tag = DROPPED;
        }
    }

    /// An async subscriber giving a `Checked` future, as `#[subscriber]` makes one: its struct,
    /// which the provider creates, handles the event, and names the subscription at `'static`.
    macro_rules! checked {
        ($name:ident, $tag:expr) => {
            #[injectable]
            #[allow(non_camel_case_types)]
            pub struct $name<'a> {
                log: &'a Log,
            }

            impl<'a, 'e> Handler<&'e Crash> for $name<'a> {
                type Output = Checked<'a, $tag>;
                fn handle(self, _: &'e Crash) -> Self::Output {
                    Checked {
                        tag: $tag,
                        polled: false,
                        log: self.log,
                    }
                }
            }

            impl Subscription for $name<'static> {
                type Event = Crash;
                type Handler<'prov> = $name<'prov>;
                const ASYNC: bool = true;
            }
        };
    }

    // Waits once, then ends.
    checked!(waits, WAITS);
    // Panics when first polled, its future in the storage that the future of `waits` held.
    checked!(panics, PANICS);

    #[module]
    #[subscribe(first)]
    pub struct Before;

    /// The second list of the provider's, with two subscribers: the steps of a second list are
    /// counted from the end of the first.
    #[module]
    #[subscribe(waits, panics)]
    pub struct After;

    #[provider]
    pub struct Provider(
        #[import] pub Before,
        #[import] pub After,
        #[provide] pub Log,
    );
}

#[test]
fn dropping_a_publish_whose_subscriber_panicked_after_another_waited_should_drop_only_its_future() {
    use panicking_after_waiting::*;
    let provider = Provider(Before, After, Log::default());
    let mut context = Context::from_waker(Waker::noop());
    {
        let mut publishing = pin!(provider.publish(&Crash));
        assert!(publishing.as_mut().poll(&mut context).is_pending());
        // `waits` ends, then `panics` panics.
        let polled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            publishing.as_mut().poll(&mut context)
        }));
        assert!(polled.is_err());
    }

    assert_eq!(provider.2.entries(), ["first", "waits ends"]);
}

#[test]
fn a_subscriber_should_borrow_dependencies_that_are_not_sync() {
    struct Tick;
    #[subscriber]
    async fn tick(_: &Tick, count: &Cell<u8>) {
        count.set(count.get() + 1);
    }
    #[module]
    #[subscribe(tick)]
    struct Ticks;
    #[provider]
    struct Provider(#[import] Ticks, #[provide] Cell<u8>);

    let provider = Provider(Ticks, Cell::new(0));
    block_on(provider.publish(&Tick));
    block_on(provider.publish(&Tick));

    assert_eq!(provider.1.get(), 2);
}

#[test]
fn a_struct_both_module_and_provider_should_run_its_subscribers_in_either_role() {
    #[subscriber]
    fn both(_: &Renamed, count: &Cell<u8>) {
        count.set(count.get() + 1);
    }
    #[provider]
    #[module]
    #[subscribe(both)]
    struct Dual(
        #[provide]
        #[export]
        Cell<u8>,
    );
    #[provider]
    struct Importer(#[import] Dual);

    let dual = Dual(Cell::new(0));
    dual.publish(&Renamed("as a provider")).now();
    assert_eq!(dual.0.get(), 1);

    let importer = Importer(Dual(Cell::new(0)));
    importer.publish(&Renamed("as a module")).now();
    assert_eq!(importer.0.0.get(), 1);
}

mod visibility {
    use nject::{module, provider, subscriber};
    use std::cell::Cell;

    /// A public event, whose subscribers are in private modules.
    pub struct Visited;

    #[subscriber]
    fn visit(_: &Visited, count: &Cell<u8>) {
        count.set(count.get() + 1);
    }

    #[module]
    #[subscribe(visit)]
    struct Private;

    /// A public module forwarding a private one.
    #[module]
    pub struct Forwarding(
        #[import]
        #[export]
        Private,
    );

    /// A public provider importing a private module, and one forwarding it.
    #[provider]
    pub struct Public(
        #[import] Private,
        #[import] Forwarding,
        #[provide] pub Cell<u8>,
    );

    pub fn public() -> Public {
        Public(Private, Forwarding(Private), Cell::new(0))
    }
}

#[test]
fn a_public_provider_should_run_the_subscribers_of_private_modules() {
    let provider = visibility::public();

    provider.publish(&visibility::Visited).now();

    // Once: both imports give the same private module.
    assert_eq!(provider.2.get(), 1);
}

mod borrowed {
    use super::*;

    /// An event borrowing what it describes.
    pub struct Renamed<'a> {
        pub old: &'a str,
        pub new: &'a str,
    }

    #[subscriber]
    fn audit(event: &Renamed<'_>, log: &Log) {
        log.record(format!("{} -> {}", event.old, event.new));
    }

    #[subscriber]
    async fn index<'a>(event: &Renamed<'a>, log: &Log) -> Result<(), &'static str> {
        wait().await;
        log.record(format!("index {}", event.new));
        Ok(())
    }

    /// An event whose type argument borrows.
    pub struct Tagged<T>(pub T);

    #[subscriber]
    fn tag(event: &Tagged<&str>, log: &Log) {
        log.record(format!("tag {}", event.0));
    }

    #[module]
    #[subscribe(audit, index, tag)]
    pub struct Names;

    #[provider]
    pub struct Provider(#[import] pub Names, #[provide] pub Log);
}

#[test]
fn subscribers_should_get_the_events_that_borrow() {
    let provider = borrowed::Provider(borrowed::Names, Log::default());
    let (old, new) = (String::from("milk"), String::from("oat milk"));
    let renamed = borrowed::Renamed {
        old: &old,
        new: &new,
    };
    let tag = String::from("dairy");

    let outcome = block_on(assert_send(provider.publish(&renamed)));
    provider.publish(&borrowed::Tagged(tag.as_str())).now();
    provider.publish(&borrowed::Tagged(&42_u8)).now();

    assert_eq!(outcome, Ok(()));
    assert_eq!(
        provider.1.entries(),
        ["milk -> oat milk", "index oat milk", "tag dairy"]
    );
}

mod generic_events {
    use super::*;
    use nject::PublishNow;

    pub struct User(pub &'static str);
    pub struct Order(pub u32);

    /// Each instance of a generic event is an event of its own.
    pub struct Created<T>(pub T);

    /// A lifetime, and a type param.
    pub struct Moved<'a, T> {
        pub from: &'a str,
        pub item: T,
    }

    /// A const param.
    pub struct Page<const N: usize>(pub [u8; N]);

    #[subscriber]
    fn user_created(event: &Created<User>, log: &Log) {
        log.record(format!("user {}", event.0.0));
    }

    #[subscriber]
    async fn order_created(event: &Created<Order>, log: &Log) {
        log.record(format!("order {}", event.0.0));
    }

    #[subscriber]
    fn user_moved(event: &Moved<'_, User>, log: &Log) {
        log.record(format!("{} moved from {}", event.item.0, event.from));
    }

    #[subscriber]
    fn page_of_two(event: &Page<2>, log: &Log) {
        log.record(format!("page {:?}", event.0));
    }

    #[module]
    #[subscribe(user_created, order_created, user_moved, page_of_two)]
    pub struct Events;

    #[provider]
    pub struct Provider(#[import] pub Events, #[provide] pub Log);

    /// Generic code publishing any `Created<T>`.
    pub fn announce<'p, T>(provider: &'p Provider, item: T)
    where
        Provider: for<'e> PublishNow<'p, 'e, Created<T>, Output = ()>,
    {
        provider.publish_now(&Created(item));
    }
}

#[test]
fn each_instance_of_a_generic_event_should_run_its_own_subscribers() {
    use generic_events::*;
    let provider = Provider(Events, Log::default());
    let from = String::from("aisle 3");

    provider.publish(&Created(User("ada"))).now();
    block_on(provider.publish(&Created(Order(7))));
    provider.publish(&Created(3_u8)).now();
    provider
        .publish(&Moved {
            from: &from,
            item: User("ada"),
        })
        .now();
    provider
        .publish(&Moved {
            from: &from,
            item: Order(7),
        })
        .now();
    provider.publish(&Page([1, 2])).now();
    provider.publish(&Page([1, 2, 3])).now();
    announce(&provider, User("bob"));
    announce(&provider, 4_u8);

    assert_eq!(
        provider.1.entries(),
        [
            "user ada",
            "order 7",
            "ada moved from aisle 3",
            "page [1, 2]",
            "user bob"
        ]
    );
}

mod generic {
    use super::*;
    use nject::{Publish, PublishNow};
    use std::pin::Pin;

    #[derive(Debug, PartialEq)]
    pub struct Failed;

    pub struct Shipped;

    #[subscriber]
    async fn ship(_: &Shipped, log: &Log) -> Result<(), Failed> {
        log.record("shipped");
        Ok(())
    }

    #[injectable]
    #[module]
    #[subscribe(ship)]
    pub struct Shipping;

    #[provider]
    #[scope(#[arg] &'scope Log)]
    #[scope(#[import] Shipping)]
    pub struct Bus;

    pub type Handling<'b> = Pin<Box<dyn Future<Output = Result<(), Failed>> + Send + 'b>>;

    /// Publishes an event of any type on the bus, as a boxed future that can be sent between
    /// threads, like a relay routing stored events.
    pub fn route<'b, E: Sync + 'b>(bus: &'b BusScope<'b>, event: &'b E) -> Handling<'b>
    where
        BusScope<'b>: Publish<'b, 'b, E, Output = Result<(), Failed>>,
        <BusScope<'b> as Publish<'b, 'b, E>>::Future: Send,
    {
        Box::pin(Publish::publish(bus, event))
    }

    /// Publishes an event of any type whose subscribers are sync, without an executor.
    pub fn record<'p, P, E>(provider: &'p P, event: &E)
    where
        P: for<'e> PublishNow<'p, 'e, E, Output = ()>,
    {
        provider.publish_now(event);
    }
}

#[test]
fn generic_code_should_publish_any_event_with_publish() {
    let log = Log::default();
    let scope = generic::Bus.scope(&log);

    let outcome = block_on(generic::route(&scope, &generic::Shipped));

    assert_eq!(outcome, Ok(()));
    assert_eq!(log.entries(), ["shipped"]);
}

#[test]
fn generic_code_should_publish_any_event_now_with_publish_now() {
    #[module]
    #[subscribe(audit_renamed, count_renamed)]
    struct Renames;
    #[provider]
    struct Provider(#[import] Renames, #[provide] Log, #[provide] Cell<u8>);

    let provider = Provider(Renames, Log::default(), Cell::new(0));
    generic::record(&provider, &Renamed("corn"));
    generic::record(&provider, &42_u8);

    assert_eq!(provider.1.entries(), ["renamed corn"]);
    assert_eq!(provider.2.get(), 1);
}

#[test]
fn a_generic_handler_should_publish_any_event_on_its_scope() {
    /// Publishes the event that it holds.
    pub struct Announce<E>(E);
    #[handler]
    async fn announce<'s, E>(message: Announce<E>, bus: &'s AppScope<'s>, log: &Log)
    where
        AppScope<'s>: for<'e> Publish<'s, 'e, E, Output = ()>,
    {
        log.record("announce");
        Publish::publish(bus, &message.0).await;
    }

    let log = Log::default();
    let scope = App(Index).scope(&log);
    block_on(scope.send(Announce(TodoDeleted)));
    block_on(scope.send(Announce(42_u8)));

    assert_eq!(log.entries(), ["announce", "log deleted", "announce"]);
}

#[test]
fn generic_code_owning_its_event_should_give_a_send_future() {
    #[subscriber]
    async fn on_deleted(_: &TodoDeleted, log: &Log) {
        wait().await;
        log.record("deleted");
    }
    #[module]
    #[subscribe(on_deleted)]
    struct Todos;
    #[provider]
    struct Provider(#[import] Todos, #[provide] Log);

    // Its signature says `Send`, for any event, which that of an `async fn` can't.
    #[allow(clippy::manual_async_fn)]
    fn route<E: Send + Sync + 'static>(
        provider: Arc<Provider>,
        event: E,
    ) -> impl Future<Output = ()> + Send + 'static
    where
        Provider: for<'p, 'e> Publish<'p, 'e, E, Output = (), Future: Send>,
    {
        async move { Publish::publish(&*provider, &event).await }
    }

    let provider = Arc::new(Provider(Todos, Log::default()));
    let routing = route(provider.clone(), TodoDeleted);
    std::thread::spawn(|| block_on(routing)).join().unwrap();

    assert_eq!(provider.1.entries(), ["deleted"]);

    // Or when it borrows the provider, for less than `'static`.
    #[allow(clippy::manual_async_fn)]
    fn route_borrowing<'a, E: Send + Sync + 'static>(
        provider: &'a Provider,
        event: E,
    ) -> impl Future<Output = ()> + Send + 'a
    where
        Provider: for<'p, 'e> Publish<'p, 'e, E, Output = (), Future: Send>,
    {
        async move { Publish::publish(provider, &event).await }
    }

    let provider = Provider(Todos, Log::default());
    let routing = route_borrowing(&provider, TodoDeleted);
    std::thread::scope(|threads| threads.spawn(|| block_on(routing)).join().unwrap());

    assert_eq!(provider.1.entries(), ["deleted"]);
}

#[test]
fn an_async_subscriber_should_take_an_event_and_a_dependency_sharing_a_lifetime() {
    struct Moved<'a, 'b>(&'a str, &'b str);
    #[subscriber]
    async fn on_moved<'a>(event: &'a Moved<'a, 'a>, log: &'a Log) {
        wait().await;
        log.record(event.0);
    }
    #[subscriber]
    async fn check<'a, 'b: 'a>(event: &Moved<'a, 'b>, log: &Log) {
        let places: [&'a str; 2] = [event.0, event.1];
        wait().await;
        log.record(places[1]);
    }
    #[module]
    #[subscribe(on_moved)]
    #[subscribe(check)]
    struct Places;
    #[provider]
    struct Provider(#[import] Places, #[provide] Log);

    let provider = Provider(Places, Log::default());
    let (from, to) = (String::from("sink"), String::from("shelf"));
    block_on(provider.publish(&Moved(&from, &to)).into_future());

    assert_eq!(provider.1.entries(), ["sink", "shelf"]);
}
