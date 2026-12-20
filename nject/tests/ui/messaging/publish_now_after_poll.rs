use nject::{module, provider, subscriber};
use std::pin::Pin;
use std::task::{Context, Waker};

struct Tick;

#[subscriber]
fn count(_: &Tick) {}

#[module]
#[subscribe(count)]
struct Clock;

#[provider]
struct App(#[import] Clock);

fn main() {
    let app = App(Clock);
    let mut publishing = app.publish(&Tick);
    let mut context = Context::from_waker(Waker::noop());
    // A publish is polled pinned: polled, it can't run its subscribers again with `now()`.
    let _ = Pin::new(&mut publishing).poll(&mut context);
    publishing.now();
}
