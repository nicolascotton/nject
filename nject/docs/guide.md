# nject guide

Start with the [quick start](../../README.md#quick-start) if you're new to `nject`.
Each example below stands on its own.

- [Write a factory](#write-a-factory)
- [Swap implementations](#swap-implementations)
- [Choose between matching sources](#choose-between-matching-sources)
- [Build a provider in stages](#build-a-provider-in-stages)
- [Scope a dependency](#scope-a-dependency)
- [Cache a value on first use](#cache-a-value-on-first-use)
- [Work with generic providers](#work-with-generic-providers)
- [Handle messages](#handle-messages)
- [Troubleshooting](#troubleshooting)

## Write a factory

Use `#[injectable]` when a struct's fields describe everything needed to build it.
If a field needs a default or a third-party constructor, choose where that decision belongs:

| Where the rule applies | Attribute |
| --- | --- |
| One field | `#[inject(expression)]` on the field |
| The type's default constructor | `#[inject(expression)]` on the type, instead of `#[injectable]` |
| One provider | `#[provide(T, expression)]` on the provider |
| Every provider that imports a module | `#[export(T, expression)]` on the module |

The expression can be a closure. Its typed arguments are dependencies. Here, the
application sets the timeout policy, while only `Client` gets the retry count.

```rust
use nject::{injectable, provider};
use std::time::Duration;

struct Config { timeout_secs: u64 }

#[provider]
#[provide(Duration, |cfg: &Config| Duration::from_secs(cfg.timeout_secs))]
struct App(#[provide] Config);

#[injectable]
struct Client {
    timeout: Duration,
    #[inject(3)]
    retries: u8,
}

let app = App(Config { timeout_secs: 10 });
let client: Client = app.provide();
assert_eq!(client.timeout, Duration::from_secs(10));
assert_eq!(client.retries, 3);
```

On a **field**, `#[provide(T, |x| ...)]` and `#[export(T, |x| ...)]` have a different
meaning: `x` is a reference to that field. For example, `#[provide(Arc<Db>, |db| db.clone())]`
on an `Arc<Db>` field gives callers an owned handle to the same database.

`#[cfg]` and `#[cfg_attr]` work on fields. Disabled fields don't need their types
or dependencies to be available. To enable a scope field conditionally, use
`#[cfg_attr(feature = "audit", scope(Audit))]` on the provider.

## Swap implementations

Expose `&dyn Trait` when callers only need the interface. The provider can stay
generic over the concrete implementation, so tests can use a different one.

```rust
use nject::{injectable, provider};

trait Clock {
    fn now(&self) -> u64;
}

struct FixedClock(u64);
impl Clock for FixedClock {
    fn now(&self) -> u64 { self.0 }
}

#[provider]
struct App<C: Clock>(#[provide(dyn Clock)] C);

#[injectable]
struct Session<'a> {
    clock: &'a dyn Clock,
}

let app = App(FixedClock(100));
let session: Session = app.provide();
assert_eq!(session.clock.now(), 100);
```

On a module field, use `#[export(dyn Clock)]` instead. The concrete type can stay
private to the crate that defines the module.

## Choose between matching sources

`nject` matches Rust types, including aliases. Use a newtype when two values with
the same representation have different meanings, such as `UserId(u64)` and `OrderId(u64)`.

For multiple sources of the **same** type, `provide::<T>()` picks the last match
in this order:

1. Modules imported by the root provider, in field order.
2. Modules imported by the current scope, if any.
3. The root provider's `#[provide]` attributes, first on the struct, then on its fields.
4. The scope's own values.

Within a module, forwarded child exports come first, followed by exports on the
struct, then its fields. A plain `#[import]` inside a module is private. Composite
modules resolve dependencies locally first, then through enclosing modules and finally
the calling provider. A child can use a sibling, a parent export, or an application
dependency. An injectable built in a module sees the same local dependencies as a
direct factory input. `All<T>` takes all matches from the nearest layer that supplies
`T`, so an outer override doesn't get mixed into a private collection.

`iter::<T>()` visits all matches in that order. It creates values as you consume
them, so `nth()` skips the factories for earlier values. If nothing matches,
`provide()` can fall back to `T`'s injectable constructor. Iteration returns an
empty iterator and never includes the fallback. A registered factory that's missing
a dependency is still a compile error.

### Wrap a value or use the whole sequence

Import `Previous` and `All` from `nject` and use them as factory inputs. The macros
replace them: an input never holds one. To request a type of your own with one of
these names, qualify it, for example `crate::models::All<u8>` or `self::Previous<u8>`.

```rust
use nject::{All, Previous, module, provider};
use std::time::Duration;

#[module]
#[export(Duration, Duration::from_secs(1))]
struct Defaults;

struct RetryBudget(Duration);

#[provider]
#[provide(Duration, |delay: Previous<Duration>| delay * 2)]
#[provide(RetryBudget, |delays: All<Duration>| RetryBudget(delays.sum()))]
struct App(#[import] Defaults);

let app = App(Defaults);
assert_eq!(app.provide::<Duration>(), Duration::from_secs(2));
assert_eq!(app.provide::<RetryBudget>().0, Duration::from_secs(3));
```

- **`Previous<T>`** wraps the previous source of the factory's output type. A
  plain input of that same type also works. A `#[provide]` checks earlier provides,
  then imports. An `#[export]` checks earlier exports in the same module, its
  children, then earlier imports in its parent. Without a previous source, the
  injectable fallback can supply the value. A `#[lazy]` field exposes `&T`, so
  its factory can wrap an earlier reference with `Previous<&T>`. An `#[inject]`
  factory creates a value no source gives, so it can't use `Previous`.
- **`All<T>`** supplies an [`Iter`](https://docs.rs/nject/latest/nject/struct.Iter.html),
  just like `iter::<T>()`: lazy, double-ended and cloneable.
  It works in `#[inject]`, `#[provide]`, `#[export]`, and `#[lazy]` factories.
  When a factory provides or exports `T`, `All<T>` visits only preceding sources.
  For example, `#[export(u32, |xs: All<u32>| xs.sum())]` adds the earlier `u32`
  values without calling itself. A leaf module includes earlier imports followed
  by its own earlier exports. A composite uses its local matches first and looks
  outside only if there are none.

## Build a provider in stages

Give the provider `#[injectable]` as well as `#[provider]` to construct it with
`init!()`. Fields are built in declaration order. A later field can use earlier
imports and shared fields, then fall back to the provider building the struct.

```rust
use nject::{init, injectable, module, provider};

#[injectable]
#[module]
#[export(u16, 5432)]
struct Defaults;

#[injectable]
#[provider]
struct App {
    #[import]
    defaults: Defaults,
    #[provide]
    #[inject(|port: u16| format!("localhost:{port}"))]
    address: String,
}

let app: App = init!();
assert_eq!(app.provide::<&String>(), "localhost:5432");
```

Struct-level factories can also supply fields during construction if they don't
need `self`. `All<T>` sees the available local sources, including earlier imports
and fields, then falls back to the outer provider if none match. A collection that
names a lifetime of the result (such as `All<&'a Config>`) borrows the outer provider.
Lazy exports, including those in nested modules, require a finished owner.

### Use a module only during construction

`init!(ConfigModule, PoolModule)` builds the modules in order, then builds the
requested type. Repeating a type creates a separate instance at each position.
If every listed constructor takes no inputs, `init!` can move those instances into
the provider's automatically injected owned imports. Its other fields must be built
without inputs, such as `#[lazy]` fields or `#[inject(expression)]` without closure
arguments. The list must supply every import, and no factory may override one. A field
with inputs borrows the list while it's created, so modules can't be moved out of it.
In that case, normal construction runs a module's constructor again so it sees the
destination's earlier imports and local overrides. Unused listed modules drop in
reverse order.

`init!(ConfigModule, ClientModule<'_>)` can compute an owned result even when
`ClientModule` borrows from `ConfigModule`. Use the block form when the result
itself borrows a temporary module's data. The bindings then live in the enclosing
Rust scope.

```rust
use nject::{init, injectable, module};

#[injectable]
#[module]
struct Settings {
    #[inject(String::from("localhost"))]
    #[export]
    host: String,
}

#[injectable]
struct Client<'a> { host: &'a String }

init! {
    let client: Client = Settings;
}
assert_eq!(client.host, "localhost");
```

Use concrete types for both the list and the result. With no list,
`init!()` also works with generic types.

## Scope a dependency

A scope borrows the root provider and adds values for one unit of work. Pass
runtime data with `#[arg]`. Other scope fields are constructed once per scope.

```rust
use nject::{injectable, provider};

struct RequestId(u64);

#[injectable]
struct Audit<'a> {
    request: &'a RequestId,
    app: &'a str,
}

#[provider]
#[provide(&str, "billing")]
#[scope(request: #[arg] RequestId)]
struct App;

let scope = App.request_scope(RequestId(42));
let audit: Audit = scope.provide();
assert_eq!((audit.app, audit.request.0), ("billing", 42));
```

Omit `request:` to generate `scope()` instead of `request_scope()`. Repeat the
attribute with the same name to add fields. A scope can import modules and can
provide a reference to itself for later requests.

In a provider factory called from a scope, typed inputs, `self.provide()` and
`self.iter()` use that scope. `Self`, field access and provider methods still
refer to the root provider. A factory can request a scope-only dependency with
a typed input or `self.provide::<T>()`. Requesting that factory on the root fails
if the dependency is missing there.

Use `'scope` in a scope field's type when it borrows an argument, for example
`#[scope(#[arg] &'scope Config)]`. A field built from earlier fields may need a
shorter borrow of the scope itself. `nject` can shorten a shared reference, but
can't assume that an arbitrary wrapper like `Request<'scope>` allows that.

## Cache a value on first use

Put `#[lazy]` on a `Lazy<T>` field to inject `T` on the first request for `&T`.
Use `#[lazy(|config: &Config| Pool::new(config))]` for a custom factory. `init!()`
creates the empty field automatically. When constructing the struct by hand, use
`Lazy::uninit()` or supply a value with `Lazy::initialized(value)`.

The field owns the cache. A root field is shared by its scopes; a scope field is
fresh in each scope. The factory uses the owner's dependencies even if a scope
requests the value first. If the factory panics, the next request retries.

`Lazy<T>` is single-threaded: a provider containing it isn't `Sync`. To share a
provider between threads, use `LazyLock<T>` instead. It needs the `std` feature, on
by default, and works the same way: the first thread to request the value creates
it while the others wait. As with `Lazy<T>`, a factory requesting its own value
again at runtime panics. A module
with a lazy factory that takes inputs must be imported by value. A borrowed module
can cache a value computed solely from its own fields, for example with
`#[lazy(|| Pool::new(&self.config))]`. A struct with lazy fields can't be both a
module and a provider. When a provider is itself imported as a module, its nested
caches must also be independent of provider inputs. Otherwise two providers could
initialize the same cache with different values.

## Work with generic providers

Use `Provider<'p, T>` when a function needs one value, or `Iterable<'p, T>`
when it needs all the sources of a type. This keeps the caller independent of
the concrete application and moves the type check to where the provider is known.

```rust
use nject::{Iterable, Provider, provider};

fn ports<'p>(p: &'p impl Iterable<'p, u16>) -> Vec<u16> {
    p.iter().collect()
}

fn current<'p>(p: &'p impl Provider<'p, u16>) -> u16 {
    p.provide()
}

#[provider]
#[provide(u16, 80)]
#[provide(u16, 443)]
struct App;

assert_eq!(ports(&App), [80, 443]);
assert_eq!(current(&App), 443);
```

For deferred construction, an injectable can store `&'a dyn Provider<'a, Job>`
and call `provide()` each time it needs a `Job`. Unlike `Lazy<Job>`, this doesn't
cache the result.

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

**“Cannot provide `T`.”** Check the requested type first. A bare field attribute
usually gives `&T`, not `T`. Check that the module exports the type and that every
intermediate module forwards it. In generic code, a type parameter in *any* source
can affect selection. Add a `Provider` or `Iterable` bound for the requested type.

**A reference doesn't live long enough.** In `#[provide]` and `#[export]`, `&Config`
means `&'prov Config`, tied to the provider borrow. An explicit `&'a Config` can
outlive that borrow if the stored reference does. Prefer `&'prov Config` for a bound
that must work for every borrow. Only the outer lifetime of a visible shared reference
can be shortened automatically. Lifetimes inside wrappers or hidden by aliases must
match. The macros reserve `'prov` for the provider borrow and `'scope` for scopes.

**A field can't borrow a sibling.** Later fields can use earlier values to build
owned results. A reference stored in the completed struct must still point to data
that outlives it. Use a factory with explicit lifetimes to combine an external borrow
with a short-lived input, or keep the owner outside the struct with block-form `init!`.

**`self` has an unexpected type.** In a `#[provide]` body, `self` is a view that
tracks which earlier sources the factory can reach. Rust automatically dereferences
it for field and method access. Use `self as &Self` when a generic function or a
trait object needs the concrete provider reference.

**“Conflicting implementations of trait `Message`.”** Two `#[handler]` functions take
the same message type: a message has one handler. To run several functions for a
message, give it a handler that calls them, or iterate over the values of a trait
exported by modules with `iter()`.

**“Type annotations needed.”** Two factory inputs of a struct may name the same type
with its lifetimes written two ways, one of them hidden (ex: `View` and `View<'_>` for
a `View<'a>`). Macros can't tell they are the same type. Write them the same way.

**“Overflow evaluating the requirement.”** Check for a dependency cycle before
raising the crate's `recursion_limit`. A factory that requests its own output may
need an earlier source. Explicit `self.provide::<T>()` and `self.iter::<T>()` calls
can reach later factories. A body with an inferred request, a body-local type in
a request, a conditional or macro-generated request, or `self` passed to other code
forms an ordering boundary. Calls between factory bodies can cross that boundary
only backwards. Use typed inputs to remove the boundary.
Re-entering a factory through a method on the concrete provider can bypass these
checks and recurse at runtime.
