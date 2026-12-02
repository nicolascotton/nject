#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::{Iterable, init, injectable, provider};
use pubsub::first::FirstModule;
use pubsub::second::SecondModule;
use pubsub::{FirstMessage, SecondMessage, Subscriber};

#[injectable]
#[provider]
struct Publisher(#[import] FirstModule, #[import] SecondModule);

impl Publisher {
    fn publish<'prov, Message>(&'prov self, msg: &'prov Message) -> Result<(), String>
    where
        Self: Iterable<'prov, &'prov dyn Subscriber<Message>>,
    {
        for sub in self.iter() {
            sub.handle(msg)?;
        }
        Ok(())
    }
}

fn main() {
    let publisher: Publisher = init!();

    publisher
        .publish(&FirstMessage)
        .expect("Failed to publish first message");

    publisher
        .publish(&SecondMessage)
        .expect("Failed to publish second message");
}
