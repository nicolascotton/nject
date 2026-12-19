use nject::{init, injectable, provider};
use pubsub::first::FirstModule;
use pubsub::second::SecondModule;
use pubsub::{FirstMessage, SecondMessage};

#[injectable]
#[provider]
struct Publisher(#[import] FirstModule, #[import] SecondModule);

fn main() {
    let publisher: Publisher = init!();

    // The subscribers are sync: `now()` runs them, in import order.
    publisher
        .publish(&FirstMessage)
        .now()
        .expect("Failed to publish first message");

    publisher
        .publish(&SecondMessage)
        .now()
        .expect("Failed to publish second message");
}
