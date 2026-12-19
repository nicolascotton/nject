use nject::{handler, module, provider};

struct Message;

#[handler]
fn handle(_: Message) {}

#[module]
#[subscribe(handle)]
struct Handlers;

#[provider]
#[subscribe()]
struct App(#[import] Handlers);

fn main() {}
