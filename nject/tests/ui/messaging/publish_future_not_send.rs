use nject::{module, provider, subscriber};
use std::cell::Cell;

struct Tick;

#[subscriber]
async fn tick(_: &Tick, count: &Cell<u8>) {
    count.set(count.get() + 1);
}

#[module]
#[subscribe(tick)]
struct Ticks;

#[provider]
struct App(#[import] Ticks, #[provide] Cell<u8>);

fn spawn<F: Future + Send>(_: F) {}

fn main() {
    let app = App(Ticks, Cell::new(0));
    spawn(app.publish(&Tick));
}
