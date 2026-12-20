//! `send` and `publish`, against calling the same functions by hand.
//!
//! Each operation is a function of [`asm`], next to its handwritten equivalent, which the benches
//! call: compare their assembly with `cargo rustc -p perf --release --lib -- --emit asm` (see the
//! README).
//!
//! The handlers and subscribers are plain functions, which the `manual` benches call directly
//! with their dependencies: the difference is what nject adds. They are never inlined, so that
//! every bench calls them the same way: else, which calls the compiler inlines decides the results.
use core::cell::Cell;
use core::future::{Future, ready};
use core::hint::black_box;
use core::pin::pin;
use core::task::{Context, Poll, Waker};
use nject::{handler, injectable, module, provider, subscriber};

/// Polls a future until it is ready. Those of these benches never wait: it polls each once.
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
    }
}

pub struct Config {
    factor: u64,
}

/// What the subscribers do: count.
#[derive(Default)]
pub struct Counter(Cell<u64>);

impl Counter {
    /// Behind a `black_box`, so that the compiler can't merge the work of several subscribers:
    /// each call does its own.
    #[inline]
    fn add(&self, value: u64) {
        self.0.set(self.0.get().wrapping_add(black_box(value)));
    }
}

#[injectable]
pub struct Service<'a> {
    config: &'a Config,
    counter: &'a Counter,
}

// ================================= send =================================

pub struct Compute(u64);

#[handler]
#[inline(never)]
fn compute(message: Compute, service: Service<'_>, config: &Config) -> u64 {
    service.counter.add(message.0);
    message.0.wrapping_mul(service.config.factor) ^ config.factor
}

pub struct ComputeLater(u64);

#[handler]
#[inline(never)]
async fn compute_later(message: ComputeLater, service: Service<'_>, config: &Config) -> u64 {
    ready(()).await;
    service.counter.add(message.0);
    message.0.wrapping_mul(service.config.factor) ^ config.factor
}

#[provider]
#[scope(#[arg] u64)]
pub struct App(#[provide] Config, #[provide] Counter);

fn app() -> App {
    App(Config { factor: 3 }, Counter::default())
}

/// A message sending another one on its scope, as a command recording an event would.
pub struct Outer(u64);

#[handler]
#[inline(never)]
async fn outer(message: Outer, scope: &AppScope<'_>, id: &u64) -> u64 {
    let inner = scope.send(ComputeLater(message.0 ^ id)).await;
    inner.wrapping_add(1)
}

/// `outer`, with its dependencies given by hand.
#[inline(never)]
async fn outer_manual(message: Outer, app: &App, id: &u64) -> u64 {
    let service = Service {
        config: &app.0,
        counter: &app.1,
    };
    let inner = compute_later(ComputeLater(message.0 ^ id), service, &app.0).await;
    inner.wrapping_add(1)
}

// ================================ publish ================================

pub struct Placed(u64);

/// Another event, whose subscribers publishing `Placed` leaves out.
pub struct Cancelled(u64);

/// Subscribers of `$event`, adding `$n` times it, `+ $offset`: subscribers of other events add
/// another offset, so that the compiler doesn't merge their identical functions.
macro_rules! subscribers {
    ($event:ident + $offset:literal: $($sync:ident, $fallible:ident, $async:ident = $n:literal;)*) => {
        $(
            #[subscriber]
            #[inline(never)]
            fn $sync(event: &$event, counter: &Counter) {
                counter.add(event.0.wrapping_mul($n) + $offset);
            }

            #[subscriber]
            #[inline(never)]
            fn $fallible(event: &$event, counter: &Counter) -> Result<(), u64> {
                counter.add(event.0.wrapping_mul($n) + $offset);
                if event.0 == u64::MAX { Err($n) } else { Ok(()) }
            }

            #[subscriber]
            #[inline(never)]
            async fn $async(event: &$event, counter: &Counter) {
                ready(()).await;
                counter.add(event.0.wrapping_mul($n) + $offset);
            }
        )*
    };
}

subscribers! { Placed + 0:
    placed_1, try_placed_1, placed_later_1 = 1;
    placed_2, try_placed_2, placed_later_2 = 2;
    placed_3, try_placed_3, placed_later_3 = 3;
    placed_4, try_placed_4, placed_later_4 = 4;
    placed_5, try_placed_5, placed_later_5 = 5;
    placed_6, try_placed_6, placed_later_6 = 6;
    placed_7, try_placed_7, placed_later_7 = 7;
    placed_8, try_placed_8, placed_later_8 = 8;
    placed_9, try_placed_9, placed_later_9 = 9;
    placed_10, try_placed_10, placed_later_10 = 10;
}

subscribers! { Cancelled + 1:
    cancelled_1, try_cancelled_1, cancelled_later_1 = 1;
    cancelled_2, try_cancelled_2, cancelled_later_2 = 2;
    cancelled_3, try_cancelled_3, cancelled_later_3 = 3;
    cancelled_4, try_cancelled_4, cancelled_later_4 = 4;
    cancelled_5, try_cancelled_5, cancelled_later_5 = 5;
}

/// Ten subscribers of `Placed`, in two modules, each beside subscribers of `Cancelled`.
#[module]
#[subscribe(
    placed_1,
    cancelled_1,
    placed_2,
    cancelled_2,
    placed_3,
    placed_4,
    placed_5
)]
pub struct Orders;

#[module]
#[subscribe(
    placed_6,
    cancelled_3,
    placed_7,
    cancelled_4,
    placed_8,
    placed_9,
    cancelled_5
)]
#[subscribe(placed_10)]
pub struct Shipping;

#[provider]
pub struct SyncApp(#[import] Orders, #[import] Shipping, #[provide] Counter);

#[module]
#[subscribe(
    try_placed_1,
    try_cancelled_1,
    try_placed_2,
    try_placed_3,
    try_placed_4
)]
#[subscribe(try_placed_5)]
pub struct TryOrders;

#[module]
#[subscribe(
    try_placed_6,
    try_placed_7,
    try_cancelled_2,
    try_placed_8,
    try_placed_9
)]
#[subscribe(try_placed_10)]
pub struct TryShipping;

#[provider]
pub struct FallibleApp(
    #[import] TryOrders,
    #[import] TryShipping,
    #[provide] Counter,
);

#[module]
#[subscribe(placed_later_1, cancelled_later_1, placed_later_2, placed_later_3)]
#[subscribe(placed_later_4, placed_later_5)]
pub struct AsyncOrders;

#[module]
#[subscribe(placed_later_6, cancelled_later_2, placed_later_7, placed_later_8)]
#[subscribe(placed_later_9, placed_later_10)]
pub struct AsyncShipping;

#[provider]
pub struct AsyncApp(
    #[import] AsyncOrders,
    #[import] AsyncShipping,
    #[provide] Counter,
);

// ======================= Without messaging: dyn exports =======================

/// What fanning out looks like without `messaging`: modules export trait objects, iterated over.
pub trait OnPlaced {
    fn on_placed(&self, event: &Placed, counter: &Counter);
}

macro_rules! dyn_subscribers {
    ($($name:ident = $n:literal;)*) => {
        $(
            pub struct $name;
            impl OnPlaced for $name {
                #[inline(never)]
                fn on_placed(&self, event: &Placed, counter: &Counter) {
                    counter.add(event.0.wrapping_mul($n));
                }
            }
        )*
    };
}

dyn_subscribers! {
    DynPlaced1 = 1; DynPlaced2 = 2; DynPlaced3 = 3; DynPlaced4 = 4; DynPlaced5 = 5;
    DynPlaced6 = 6; DynPlaced7 = 7; DynPlaced8 = 8; DynPlaced9 = 9; DynPlaced10 = 10;
}

#[module]
#[export(&'prov dyn OnPlaced, &DynPlaced1)]
#[export(&'prov dyn OnPlaced, &DynPlaced2)]
#[export(&'prov dyn OnPlaced, &DynPlaced3)]
#[export(&'prov dyn OnPlaced, &DynPlaced4)]
#[export(&'prov dyn OnPlaced, &DynPlaced5)]
pub struct DynOrders;

#[module]
#[export(&'prov dyn OnPlaced, &DynPlaced6)]
#[export(&'prov dyn OnPlaced, &DynPlaced7)]
#[export(&'prov dyn OnPlaced, &DynPlaced8)]
#[export(&'prov dyn OnPlaced, &DynPlaced9)]
#[export(&'prov dyn OnPlaced, &DynPlaced10)]
pub struct DynShipping;

#[provider]
pub struct DynApp(
    #[import] DynOrders,
    #[import] DynShipping,
    #[provide] Counter,
);

pub fn sync_app() -> SyncApp {
    SyncApp(Orders, Shipping, Counter::default())
}

pub fn fallible_app() -> FallibleApp {
    FallibleApp(TryOrders, TryShipping, Counter::default())
}

pub fn async_app() -> AsyncApp {
    AsyncApp(AsyncOrders, AsyncShipping, Counter::default())
}

pub fn dyn_app() -> DynApp {
    DynApp(DynOrders, DynShipping, Counter::default())
}

/// One operation each, by nject and by hand, from the same arguments. Never inlined, and not
/// mangled, so that their assembly can be found and compared.
pub mod asm {
    use super::*;

    #[unsafe(no_mangle)]
    #[inline(never)]
    pub fn nject_send_sync(app: &App, value: u64) -> u64 {
        app.send(Compute(value))
    }

    #[unsafe(no_mangle)]
    #[inline(never)]
    pub fn manual_send_sync(app: &App, value: u64) -> u64 {
        let service = Service {
            config: &app.0,
            counter: &app.1,
        };
        compute(Compute(value), service, &app.0)
    }

    #[unsafe(no_mangle)]
    #[inline(never)]
    pub fn nject_send_async(app: &App, value: u64) -> u64 {
        block_on(app.send(ComputeLater(value)))
    }

    #[unsafe(no_mangle)]
    #[inline(never)]
    pub fn manual_send_async(app: &App, value: u64) -> u64 {
        let service = Service {
            config: &app.0,
            counter: &app.1,
        };
        block_on(compute_later(ComputeLater(value), service, &app.0))
    }

    #[unsafe(no_mangle)]
    #[inline(never)]
    pub fn nject_send_on_new_scope(app: &App, id: u64) -> u64 {
        block_on(app.scope(id).send(Outer(id)))
    }

    #[unsafe(no_mangle)]
    #[inline(never)]
    pub fn manual_send_on_new_scope(app: &App, id: u64) -> u64 {
        block_on(outer_manual(Outer(id), app, &id))
    }

    #[unsafe(no_mangle)]
    #[inline(never)]
    pub fn nject_publish_now(app: &SyncApp, event: &Placed) {
        app.publish(event).now();
    }

    #[unsafe(no_mangle)]
    #[inline(never)]
    pub fn manual_publish_now(app: &SyncApp, event: &Placed) {
        let counter = &app.2;
        placed_1(event, counter);
        placed_2(event, counter);
        placed_3(event, counter);
        placed_4(event, counter);
        placed_5(event, counter);
        placed_6(event, counter);
        placed_7(event, counter);
        placed_8(event, counter);
        placed_9(event, counter);
        placed_10(event, counter);
    }

    #[unsafe(no_mangle)]
    #[inline(never)]
    pub fn nject_publish_fallible(app: &FallibleApp, event: &Placed) -> Result<(), u64> {
        app.publish(event).now()
    }

    #[unsafe(no_mangle)]
    #[inline(never)]
    pub fn manual_publish_fallible(app: &FallibleApp, event: &Placed) -> Result<(), u64> {
        let counter = &app.2;
        try_placed_1(event, counter)?;
        try_placed_2(event, counter)?;
        try_placed_3(event, counter)?;
        try_placed_4(event, counter)?;
        try_placed_5(event, counter)?;
        try_placed_6(event, counter)?;
        try_placed_7(event, counter)?;
        try_placed_8(event, counter)?;
        try_placed_9(event, counter)?;
        try_placed_10(event, counter)
    }

    #[unsafe(no_mangle)]
    #[inline(never)]
    pub fn nject_publish_async(app: &AsyncApp, event: &Placed) {
        block_on(app.publish(event));
    }

    #[unsafe(no_mangle)]
    #[inline(never)]
    pub fn manual_publish_async(app: &AsyncApp, event: &Placed) {
        let counter = &app.2;
        block_on(async {
            placed_later_1(event, counter).await;
            placed_later_2(event, counter).await;
            placed_later_3(event, counter).await;
            placed_later_4(event, counter).await;
            placed_later_5(event, counter).await;
            placed_later_6(event, counter).await;
            placed_later_7(event, counter).await;
            placed_later_8(event, counter).await;
            placed_later_9(event, counter).await;
            placed_later_10(event, counter).await;
        });
    }

    #[unsafe(no_mangle)]
    #[inline(never)]
    pub fn iter_dyn(app: &DynApp, event: &Placed) {
        for subscriber in app.iter::<&dyn OnPlaced>() {
            subscriber.on_placed(event, &app.2);
        }
    }
}

#[cfg(test)]
mod benches {
    use super::asm::*;
    use super::*;
    use crate::ITERATION_COUNT;
    use test::Bencher;

    /// Benches `$op` called `ITERATION_COUNT` times on `$app`, with `$input` of `i`.
    ///
    /// The app is on the heap: on the stack, the counter that the subscribers update is next to the
    /// frames of the operations, and the time of an operation then varies by a few percent with the
    /// layout of its frame, as much as between nject and the same calls by hand.
    macro_rules! bench {
        ($($name:ident: $op:ident($app:expr, |$i:ident| $input:expr);)*) => {
            $(
                #[bench]
                fn $name(b: &mut Bencher) {
                    let app = std::boxed::Box::new($app);
                    b.iter(|| {
                        for $i in 0..ITERATION_COUNT as u64 {
                            let _ = black_box($op(&app, $input));
                        }
                    });
                }
            )*
        };
    }

    bench! {
        send_sync: nject_send_sync(app(), |i| black_box(i));
        send_sync_manual: manual_send_sync(app(), |i| black_box(i));
        send_async: nject_send_async(app(), |i| black_box(i));
        send_async_manual: manual_send_async(app(), |i| black_box(i));
        send_on_new_scope: nject_send_on_new_scope(app(), |i| black_box(i));
        send_on_new_scope_manual: manual_send_on_new_scope(app(), |i| black_box(i));
        publish_now: nject_publish_now(sync_app(), |i| &Placed(black_box(i)));
        publish_now_manual: manual_publish_now(sync_app(), |i| &Placed(black_box(i)));
        publish_fallible: nject_publish_fallible(fallible_app(), |i| &Placed(black_box(i)));
        publish_fallible_manual: manual_publish_fallible(fallible_app(), |i| &Placed(black_box(i)));
        publish_async: nject_publish_async(async_app(), |i| &Placed(black_box(i)));
        publish_async_manual: manual_publish_async(async_app(), |i| &Placed(black_box(i)));
        dyn_iter: iter_dyn(dyn_app(), |i| &Placed(black_box(i)));
    }

    #[test]
    fn the_benches_compute_the_same() {
        let manual = Counter::default();
        for i in 0..3 {
            let event = Placed(i);
            placed_1(&event, &manual);
            placed_2(&event, &manual);
            placed_3(&event, &manual);
            placed_4(&event, &manual);
            placed_5(&event, &manual);
            placed_6(&event, &manual);
            placed_7(&event, &manual);
            placed_8(&event, &manual);
            placed_9(&event, &manual);
            placed_10(&event, &manual);
        }
        let sync = SyncApp(Orders, Shipping, Counter::default());
        let fallible = FallibleApp(TryOrders, TryShipping, Counter::default());
        let asynchronous = AsyncApp(AsyncOrders, AsyncShipping, Counter::default());
        let dynamic = DynApp(DynOrders, DynShipping, Counter::default());
        for i in 0..3 {
            sync.publish(&Placed(i)).now();
            fallible.publish(&Placed(i)).now().unwrap();
            block_on(asynchronous.publish(&Placed(i)));
            for subscriber in dynamic.iter::<&dyn OnPlaced>() {
                subscriber.on_placed(&Placed(i), &dynamic.2);
            }
        }
        let expected = manual.0.get();
        assert_eq!(
            [
                sync.2.0.get(),
                fallible.2.0.get(),
                asynchronous.2.0.get(),
                dynamic.2.0.get()
            ],
            [expected; 4]
        );

        let app = app();
        let service = Service {
            config: &app.0,
            counter: &app.1,
        };
        assert_eq!(app.send(Compute(7)), compute(Compute(7), service, &app.0));
    }
}
