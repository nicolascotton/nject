use nject::{handler, provider};
use std::cell::Cell;

struct Increment;

#[handler]
async fn increment(_: Increment, count: &Cell<u8>) {
    count.set(count.get() + 1);
}

#[provider]
struct App(#[provide] Cell<u8>);

fn spawn<F: Future + Send>(_: F) {}

fn main() {
    let app = App(Cell::new(0));
    spawn(app.send(Increment));
}
