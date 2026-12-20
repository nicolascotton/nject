use nject::{handler, injectable, module, provider, subscriber};

struct Message;

#[handler]
fn handle(_: Message) {}

#[module]
#[subscribe(handle)]
struct Handlers;

#[provider]
#[subscribe()]
struct App(#[import] Handlers);

struct Event;

#[subscriber]
fn on_event(_: &Event) {}

#[injectable]
#[module]
struct Scoped;

// A scope has no subscribers of its own: neither alone, nor on a scope field, which the scope still
// has.
#[provider]
#[scope(#[subscribe(on_event)])]
struct ScopeAlone;

#[provider]
#[scope(#[subscribe(on_event)] #[import] Scoped)]
struct ScopeField;

fn main() {
    ScopeField.scope().publish(&Event).now();
}
