# Messaging

With the `messaging` feature, a provider sends messages to the functions handling
them, and creates their dependencies.

```toml
[dependencies]
nject = { path = "../nject/nject", features = ["messaging"] }
```

- [Handle messages](#handle-messages)
- [Troubleshooting](#troubleshooting)

## Handle messages

Give each message a function that handles it, and mark the function `#[handler]`.
Its first argument is the message. The others are its dependencies, which the
provider creates like the inputs of a factory. `send(message)` finds the handler
from the message's type, calls it, and returns what it returns.

Here, each message gets a scope of its own. A handler sends further messages on
that scope, so their handlers share its values.

```rust
use nject::{handler, provider};
use std::cell::RefCell;

#[derive(Default)]
struct Ledger(RefCell<Vec<i64>>);

struct Deposit(i64);
struct Balance;

#[handler]
fn deposit(message: Deposit, ledger: &Ledger, bus: &AppScope<'_>) -> i64 {
    ledger.0.borrow_mut().push(message.0);
    bus.send(Balance)
}

#[handler]
fn balance(_: Balance, ledger: &Ledger) -> i64 {
    ledger.0.borrow().iter().sum()
}

#[provider]
#[scope(#[arg] &'scope Ledger)]
struct App;

let ledger = Ledger::default();
assert_eq!(App.scope(&ledger).send(Deposit(20)), 20);
assert_eq!(App.scope(&ledger).send(Deposit(22)), 42);
```

A handler can be an `async fn`: `send` then returns its future, which is `Send`
when the dependencies allow it. The function stays as written, and can be private.
Sending a message whose handler misses a dependency doesn't compile.

A message has one handler, and must not borrow (ex: `String`, not `&str`). A
handler can't be generic over types. For a generic message, implement `Message`
and `Handler` by hand, with an injectable handler.

### Wrap every message

Code generic over messages can open the scope, send the message there, then act
on the outcome (ex: commit a transaction). Bound it for every borrow of the scope:

```rust
use nject::{Handler, Message, Provider, handler, provider};

#[derive(Default)]
struct Work;

impl Work {
    fn commit(self) {}
}

#[provider]
#[scope(#[arg] &'scope Work)]
struct App;

impl App {
    async fn run<M, R>(&self, message: M) -> R
    where
        M: Message,
        for<'s> AppScope<'s>: Provider<'s, M::Handler<'s>>,
        for<'s> <M::Handler<'s> as Handler<M>>::Output: Future<Output = R>,
    {
        let work = Work::default();
        let output = self.scope(&work).send(message).await;
        work.commit();
        output
    }
}

struct Save(u8);

#[handler]
async fn save(message: Save, _work: &Work) -> u8 {
    message.0
}

// A future: await it, or run it with your executor.
let _saved = App.run(Save(42));
```

## Troubleshooting

**“Conflicting implementations of trait `Message`.”** Two `#[handler]` functions take
the same message type: a message has one handler. To run several functions for a
message, give it a handler that calls them, or iterate over the values of a trait
exported by modules with `iter()`.
