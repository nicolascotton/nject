# Messaging

With the `messaging` feature, a provider sends messages to the functions handling
them, publishes events to the functions subscribing to them, and creates their
dependencies.

```toml
[dependencies]
nject = { path = "../nject/nject", features = ["messaging"] }
```

- [Handle messages](#handle-messages)
- [Publish events](#publish-events)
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

`#[inject(..)]` on an argument gives that dependency, as on the field of an
injectable struct: a value, or a closure whose typed arguments are dependencies.

```rust
use nject::{handler, provider};

struct Config {
    retries: u8,
}

struct Fetch(&'static str);

#[handler]
fn fetch(
    message: Fetch,
    #[inject(|config: &Config| config.retries + 1)] attempts: u8,
    #[inject("GET")] method: &str,
) -> String {
    format!("{method} {} in up to {attempts} attempts", message.0)
}

#[provider]
struct App(#[provide] Config);

let app = App(Config { retries: 2 });
assert_eq!(app.send(Fetch("/todos")), "GET /todos in up to 3 attempts");
```

A message has one handler. It is a type of the crate defining its handler, since
`#[handler]` implements `Message` for it.

### Borrow in a message

A message can borrow what it holds. Its handler writes its lifetimes, and can
return what borrows it. When the dependencies are borrowed too, name the lifetime
that the output borrows, as for any function.

```rust
use nject::{handler, provider};

struct Search<'a> {
    text: &'a str,
}

#[handler]
fn search<'m>(message: Search<'m>, separator: &char) -> Vec<&'m str> {
    message.text.split(*separator).collect()
}

#[provider]
struct App(#[provide] char);

let text = String::from("oat milk");
let words = App(' ').send(Search { text: &text });
assert_eq!(words, ["oat", "milk"]);
```

The output borrows the message or the dependencies: it can't name a lifetime that they
share. An `impl Trait` borrows both, unless `use` names what it borrows (ex:
`impl Iterator<Item = &'m str> + use<'m>`, which outlives the provider).

### Handle a generic message

A handler can be generic over the types and the constants of its message, with
bounds. Its dependencies can use them: the provider gives those of the message
sent. Sending a message whose types miss a bound, or a dependency, doesn't compile.

```rust
use nject::{handler, provider};
use std::cell::RefCell;

trait Entity {
    const TABLE: &'static str;
}

struct User(&'static str);

impl Entity for User {
    const TABLE: &'static str = "users";
}

struct Repository<T>(RefCell<Vec<T>>);

struct Save<T>(T);

#[handler]
fn save<T: Entity>(message: Save<T>, repository: &Repository<T>) -> String {
    let mut rows = repository.0.borrow_mut();
    rows.push(message.0);
    format!("{} {}", rows.len(), T::TABLE)
}

#[provider]
struct App(#[provide] Repository<User>);

let app = App(Repository(RefCell::default()));
assert_eq!(app.send(Save(User("Ada"))), "1 users");
assert_eq!(app.send(Save(User("Bob"))), "2 users");
```

The type of the message names each generic parameter, which is how `send` finds
them: hold a `PhantomData<T>` for one that no field uses. A bound can also give one,
as `R` for a message holding an `F: FnOnce(&Config) -> R`. A type that a dependency
uses is `'static`, since the handler can be created from any borrow of the
provider. One that only the message uses can borrow.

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

## Publish events

An event can have any number of subscribers. Mark each with `#[subscriber]`: it
takes the event first, by reference, and its other arguments are dependencies,
like the inputs of a factory. List the subscribers on the module they belong to,
or on the provider, with `#[subscribe(..)]`.

`publish(&event)` runs the subscribers of the imported modules, in import order,
then the provider's own. Only the subscribers of that event run: they are found
at compile time, without a registry, and nothing is boxed. A subscriber that no
`#[subscribe]` lists never runs, and nothing warns about it.

```rust
use nject::{module, provider, subscriber};
use std::cell::RefCell;

#[derive(Default)]
struct Log(RefCell<Vec<String>>);

struct OrderPlaced(u32);

#[subscriber]
fn confirm(event: &OrderPlaced, log: &Log) {
    log.0.borrow_mut().push(format!("confirm {}", event.0));
}

#[subscriber]
fn reserve(event: &OrderPlaced, log: &Log) -> Result<(), String> {
    log.0.borrow_mut().push(format!("reserve {}", event.0));
    Ok(())
}

#[module]
#[subscribe(confirm)]
struct Mail;

#[module]
#[subscribe(reserve)]
struct Stock;

#[provider]
struct App(#[import] Mail, #[import] Stock, #[provide] Log);

let app = App(Mail, Stock, Log::default());
assert_eq!(app.publish(&OrderPlaced(7)).now(), Ok(()));
assert_eq!(*app.2.0.borrow(), ["confirm 7", "reserve 7"]);
```

`publish` returns a future. Awaited, it runs each subscriber in turn, the sync
ones included, and creates a subscriber's dependencies when its turn comes. Like
a handler's, they can be given by `#[inject(..)]`. When
every subscriber of the event is sync, `now()` runs them without an executor; with
an async one, it doesn't compile.

Publishing gives `()`, or the first error: after a subscriber returning
`Result<(), E>` fails, the next ones don't run. The subscribers of an event that
can fail return the same error type.

An event can borrow what it describes. Its subscribers write its lifetimes, and
get it whatever they are: publishing compares events without their lifetimes.

```rust
use nject::{module, provider, subscriber};
use std::cell::RefCell;

struct Renamed<'a> {
    old: &'a str,
    new: &'a str,
}

#[subscriber]
fn audit(event: &Renamed<'_>, log: &RefCell<Vec<String>>) {
    log.borrow_mut().push(format!("{} -> {}", event.old, event.new));
}

#[module]
#[subscribe(audit)]
struct Todos;

#[provider]
struct App(#[import] Todos, #[provide] RefCell<Vec<String>>);

let app = App(Todos, RefCell::new(Vec::new()));
let (old, new) = (String::from("milk"), String::from("oat milk"));
app.publish(&Renamed { old: &old, new: &new }).now();
assert_eq!(*app.1.borrow(), ["milk -> oat milk"]);
```

Each instance of a generic event is an event of its own (ex: `Created<User>` and
`Created<Order>`), and a subscriber can't be generic over types: publishing finds
the subscribers from the event's type. To share one between instances, write its
logic as a generic function, called by a subscriber for each instance.

```rust
use nject::{module, provider, subscriber};
use std::cell::RefCell;
use std::fmt::Display;

struct Created<T>(T);

#[derive(Default)]
struct Log(RefCell<Vec<String>>);

/// The logic, once for every instance.
fn audit<T: Display>(event: &Created<T>, log: &Log) {
    log.0.borrow_mut().push(format!("created {}", event.0));
}

#[subscriber]
fn audit_name(event: &Created<String>, log: &Log) {
    audit(event, log)
}

#[subscriber]
fn audit_number(event: &Created<u32>, log: &Log) {
    audit(event, log)
}

#[module]
#[subscribe(audit_name, audit_number)]
struct Audit;

#[provider]
struct App(#[import] Audit, #[provide] Log);

let app = App(Audit, Log::default());
app.publish(&Created(String::from("ada"))).now();
app.publish(&Created(7_u32)).now();
assert_eq!(*app.1.0.borrow(), ["created ada", "created 7"]);
```

A module gives the subscribers of the modules it imports only when it forwards
them with `#[export] #[import]`, as it does their exports. A module's subscribers
run once for each event, at the first place the imports give them, even when
several imports forward the module, the provider imports it twice, or imports
several instances of a generic module: the provider creates their dependencies,
so running them again would repeat them. A module or provider listing a
subscriber twice doesn't compile, but two modules listing the same subscriber
each run it. A scope runs the subscribers of its provider's imports, then of its
own imports, then the provider's own.

The future borrows the provider, which creates the dependencies, and the event.
It can be sent between threads only if both can be shared between them (`Sync`),
and the futures of the async subscribers can be sent: a provider with a `Lazy<T>`
field can't be shared, one with a `LazyLock<T>` can, if `T` can be.

Generic code requires `Publish<'p, 'e, E>`, whose `Output` and `Future` it can
bound (ex: `Output = Result<(), MyError>`, `Future: Send`), and publishes with
`Publish::publish(provider, &event)`. To run the subscribers without an
executor, it requires `PublishNow<'p, 'e, E>`, and publishes with
`provider.publish_now(&event)`.

A future written in generic code can own the event it publishes, as when each type
of a stored event is routed generically. It can be sent between threads, even when it
borrows the provider. To spawn it on an executor, which often needs a `'static`
future, own the provider too, as an `Arc`:

```rust
use nject::{Publish, module, provider, subscriber};
use std::sync::{Arc, Mutex};

struct Shipped(u32);

#[subscriber]
async fn track(event: &Shipped, log: &Mutex<Vec<u32>>) {
    log.lock().unwrap().push(event.0);
}

#[module]
#[subscribe(track)]
struct Tracking;

#[provider]
struct App(#[import] Tracking, #[provide] Mutex<Vec<u32>>);

fn route<E>(app: Arc<App>, event: E) -> impl Future<Output = ()> + Send + 'static
where
    E: Send + Sync + 'static,
    App: for<'p, 'e> Publish<'p, 'e, E, Output = (), Future: Send>,
{
    async move { Publish::publish(&*app, &event).await }
}

let app = Arc::new(App(Tracking, Mutex::default()));
let _routing = route(app, Shipped(7)); // Spawn it on your executor.
```

Rust can't yet prove `Send` such a future when it publishes on a borrowed scope,
nor when its event borrows ([rust#100013](https://github.com/rust-lang/rust/issues/100013)).
Publish from code knowing the event instead, ex: a `#[handler]` for each event,
which the generic code sends.

## Troubleshooting

**“Conflicting implementations of trait `Message`.”** Two `#[handler]` functions take
the same message type: a message has one handler. To run several functions for a
message, publish it as an event, with a `#[subscriber]` for each.

**“Struct is not supported in traits or impls.”** A `#[handler]` or `#[subscriber]`
function is in an `impl` block: the attribute adds a struct beside the function,
which an `impl` can't hold. Make it a free function, in a module.

**“Only traits defined in the current crate can be implemented for types defined
outside of the crate.”** A `#[handler]` takes a message of another crate (ex:
`String`), for which it can't implement `Message`. Wrap the message in a type of
your crate: `struct Rename(String)`.

**“Cannot use the associated type of a trait with uninferred generic parameters.”** A
bound of a generic `#[handler]` names an associated type of a trait that borrows the
provider (ex: `T::Out`, with `T: Load<'a>`). Name its trait: `<T as Load<'a>>::Out`.

**“The subscribers of an event fail with different errors.”** Publishing gives the
first error of the subscribers of an event, so those that can fail return the same
`Result<(), E>`. Give them a shared error type (ex: an enum, or a boxed error).

**“… is an async subscriber of the event: it can't run in `now()`.”** `now()` runs
the subscribers without an executor, so they must all be sync. Await the publish
instead.
