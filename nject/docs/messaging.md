# Messaging

With the `messaging` feature, a provider sends messages to the functions handling
them, and creates their dependencies.

```toml
[dependencies]
nject = { version = "0.7", features = ["messaging"] }
```

- [Handle a message](#handle-a-message)
- [Borrow in a message](#borrow-in-a-message)
- [Handle a generic message](#handle-a-generic-message)
- [Wrap every message](#wrap-every-message)
- [Troubleshooting](#troubleshooting)

## Handle a message

Give each message a function that handles it, and mark the function `#[handler]`.
Its first argument is the message. The others are its dependencies, which the
provider creates like the inputs of a factory. The provider finds the handler from
the message's type:

| The handler | How to send its message |
| --- | --- |
| An `async fn` | `send(message)`, which returns its future |
| Any other function | `send_now(message)`, which returns what it returns |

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
    bus.send_now(Balance)
}

#[handler]
fn balance(_: Balance, ledger: &Ledger) -> i64 {
    ledger.0.borrow().iter().sum()
}

#[provider]
#[scope(#[arg] &'scope Ledger)]
struct App;

let ledger = Ledger::default();
assert_eq!(App.scope(&ledger).send_now(Deposit(20)), 20);
assert_eq!(App.scope(&ledger).send_now(Deposit(22)), 42);
```

The future of an `async fn` isn't boxed, and is `Send` when the dependencies allow it.

```rust
use nject::{handler, provider};

struct Store(u32);

struct Load(u32);

#[handler]
async fn load(message: Load, store: &Store) -> u32 {
    store.0 + message.0
}

#[provider]
struct App(#[provide] Store);

let app = App(Store(40));
let _loaded = app.send(Load(2)); // Await it, or run it with your executor.
```

The function stays as written, and can be private. Sending a message whose handler
misses a dependency doesn't compile.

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
assert_eq!(app.send_now(Fetch("/todos")), "GET /todos in up to 3 attempts");
```

A message has one handler. It is a type of the crate defining its handler, since
`#[handler]` implements `Message` for it.

## Borrow in a message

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
let words = App(' ').send_now(Search { text: &text });
assert_eq!(words, ["oat", "milk"]);
```

The output borrows the message or the dependencies: it can't name a lifetime that they
share. The future of an `async fn` can borrow both.

A handler can't return `impl Trait`, which stable Rust can't name: name the type, or box
it (ex: `Box<dyn Iterator<Item = u8> + '_>`).

## Handle a generic message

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
assert_eq!(app.send_now(Save(User("Ada"))), "1 users");
assert_eq!(app.send_now(Save(User("Bob"))), "2 users");
```

The type of the message names each generic parameter, which is how a provider
finds them: hold a `PhantomData<T>` for one that no field uses. A bound can also give one,
as `R` for a message holding an `F: FnOnce(&Config) -> R`. A type that a dependency
uses is `'static`, since the handler can be created from any borrow of the
provider. One that only the message uses can borrow.

## Wrap every message

Code generic over messages can open the scope, send the message there, then act
on the outcome (ex: commit a transaction). Bound it for every borrow of the scope, with
`Handler` for the messages of `async fn`s, or `HandlerNow` for the others:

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
        for<'s> M::Handler<'s>: Handler<M, Output = R>,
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
the same message type: a message has one handler.

**“The handler of `Greet` isn't an `async fn`”**, or **“is an `async fn`”.** `send` returns
the future of an `async fn`, and `send_now` the value of any other function.

**“Struct is not supported in traits or impls.”** A `#[handler]` function is
in an `impl` block: the attribute adds a struct beside the function, which an `impl`
can't hold. Make it a free function, in a module.

**“Only traits defined in the current crate can be implemented for types defined
outside of the crate.”** A `#[handler]` takes a message of another crate (ex:
`String`), for which it can't implement `Message`. Wrap the message in a type of
your crate: `struct Rename(String)`.

**“Cannot use the associated type of a trait with uninferred generic parameters.”** A
bound of a generic `#[handler]` names an associated type of a trait that borrows the
provider (ex: `T::Out`, with `T: Load<'a>`). Name its trait: `<T as Load<'a>>::Out`.
