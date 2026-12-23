# nject guide

Start with the [quick start](../../README.md#quick-start) if you're new to `nject`.
Each example below stands on its own.

- [Write a factory](#write-a-factory)
- [Swap implementations](#swap-implementations)
- [Organize code with modules](#organize-code-with-modules)
- [Choose between matching sources](#choose-between-matching-sources)
- [Build a provider in stages](#build-a-provider-in-stages)
- [Scope a dependency](#scope-a-dependency)
- [Cache a value on first use](#cache-a-value-on-first-use)
- [Work with generic providers](#work-with-generic-providers)
- [Troubleshooting](#troubleshooting)

With the `messaging` feature, nject also sends messages to the functions handling
them: see [messaging](messaging.md).

## Write a factory

Use `#[injectable]` when a struct's fields describe everything needed to build it.
If a field needs a default or a third-party constructor, choose where that decision belongs:

| Where the rule applies | Attribute |
| --- | --- |
| One field | `#[inject(expression)]` on the field |
| The type's default constructor | `#[inject(expression)]` on the type, instead of `#[injectable]` |
| One provider | `#[provide(T, expression)]` on the provider |
| Every provider that imports a module | `#[export(T, expression)]` on the module |

The expression can be a closure. Its typed arguments are dependencies, and an
elided lifetime (`&Config`) borrows the provider. Here, the application sets the
timeout policy, while only `Client` gets the retry count.

```rust
use nject::{inject, injectable, provider};
use std::time::Duration;

struct Config { timeout_secs: u64 }

#[provider]
#[provide(Duration, |cfg: &Config| Duration::from_secs(cfg.timeout_secs))]
struct App(#[provide] Config);

// The default constructor of a type that isn't `#[injectable]`.
#[inject(|timeout: Duration| Self { timeout, verbose: false })]
struct Logger {
    timeout: Duration,
    verbose: bool,
}

#[injectable]
struct Client {
    timeout: Duration,
    #[inject(3)]
    retries: u8,
    logger: Logger,
}

let app = App(Config { timeout_secs: 10 });
let client: Client = app.provide();
assert_eq!(client.timeout, Duration::from_secs(10));
assert_eq!(client.retries, 3);
assert!(!client.logger.verbose);
```

On a **field**, `#[provide(T, |x| ...)]` and `#[export(T, |x| ...)]` have a different
meaning: `x` is a reference to that field. For example, `#[provide(Arc<Db>, |db| db.clone())]`
on an `Arc<Db>` field gives callers an owned handle to the same database. A bare
`#[provide]` on a field holding `&mut T` gives `&T`.

Injectables can be generic: the requested type gives their parameters.

```rust
use nject::{injectable, provider};

#[injectable]
struct Repo;

#[injectable]
struct Service<T> {
    store: T,
}

#[provider]
struct App;

let _service: Service<Repo> = App.provide();
```

A factory input written `All<T>` gets every value of `T` (see
[below](#use-all-the-values-of-a-type)).

`#[cfg]` and `#[cfg_attr]` on fields apply to injection, imports, exports and provides:
disabled fields don't need their types or dependencies to exist. To add a scope field
conditionally, put `#[cfg_attr(condition, scope(...))]` on the provider. The `allow`
and `expect` lint attributes of a struct also apply to the code generated for it.

## Swap implementations

Expose `&dyn Trait` when callers only need the interface. The provider can stay
generic over the concrete implementation, so tests can use a different one. To give
an owned trait object, use a factory (ex: `#[provide(Box<dyn Clock>, |c: FixedClock| Box::new(c))]`).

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

A field whose type is a generic parameter can't be provided as is (`#[provide] value: C`):
the implementation for `&C` would overlap with the one for injectable types, because
another crate could implement `Injectable` for a reference to its own type. Provide it
as a trait object, as above.

## Organize code with modules

A module chooses what the providers importing it can request:

- **Internal types**, private to the module's crate or Rust module, are exported
  with `#[export]` on a field: the providers importing the module can inject them
  without naming them.
- **Public types** are exported on the struct, with `#[export(T, expression)]`. Their
  types are resolved where the module is defined.

```rust
use nject::{init, injectable, provider};

mod users {
    use nject::{injectable, module};

    #[injectable]
    struct Store(#[inject(vec!["Ada".to_owned()])] Vec<String>); // Not visible outside.

    #[injectable]
    pub struct Service<'a> {
        store: &'a Store,
    }

    impl Service<'_> {
        pub fn first(&self) -> &str {
            &self.store.0[0]
        }
    }

    #[injectable]
    #[module]
    #[export(usize, |store: &Store| store.0.len())]
    pub struct UsersModule {
        #[export]
        store: Store,
    }
}

#[injectable]
#[provider]
struct App {
    #[import]
    users: users::UsersModule,
}

let app: App = init!();
assert_eq!(app.provide::<users::Service>().first(), "Ada");
assert_eq!(app.provide::<usize>(), 1);
```

Modules can be generic. Their generic parameters can be used in the exports on the
struct, and are given where the module is imported:

```rust
use nject::{init, injectable, provider};

mod sub {
    use nject::{injectable, module};

    #[injectable]
    struct Repeat(#[inject(3)] usize); // Not visible outside of module.

    #[injectable]
    #[module]
    #[export(Vec<T>, |x: T| vec![x; self.repeat.0])]
    pub struct Module<T: Clone> {
        // Internal exports don't need to use the generic parameters. When they don't,
        // the module can only be imported once per provider (scopes included).
        #[export]
        repeat: Repeat,
        #[inject(core::marker::PhantomData)]
        marker: core::marker::PhantomData<T>,
    }
}

#[injectable]
#[provider]
#[provide(i32, 7)]
struct Provider(#[import] sub::Module<i32>);

let provider: Provider = init!();
assert_eq!(provider.provide::<Vec<i32>>(), vec![7, 7, 7]);
```

Modules can live in other crates, and be imported through any path naming the struct,
including `use` renames and re-exports.

Limitations:

1. A provider imports a module once, including in its scopes. An internal type can
   only be exported by a single module: to share a type between modules, make it
   visible to the provider (ex: `pub(crate)`) and export it on the struct.
1. Public exported types must be at least as visible as the module struct (ex: a module
   exporting a `pub(crate)` type is `pub(crate)` or less visible).
1. An internal export can't be a generic parameter (`#[export] value: T`): its
   implementation would cover types of other crates. Export it on the struct instead
   (ex: `#[export(&'prov T, &self.value)]`).
1. A generic provider importing a module with its own generic parameters (ex: `Provider<T>`
   importing `Module<T>`) can't get the exports that are a generic parameter or a
   reference to it (ex: `T` or `&'prov T`), nor two exports that are the same type for
   some generic args (ex: `Vec<T>` and `Vec<u8>`): their implementations overlap. Import
   the module with concrete generic args instead (ex: `Module<String>`).
1. A type exported on a module struct can't also be `#[injectable]`, and a type exported
   on a module field can't also be given by a `#[provide]`: they would conflict.

## Choose between matching sources

When several sources give a type, **the last one written wins**: the provider's last
`#[provide]` of the type, otherwise the last export of the type in the last module
exporting it, in import order. Attributes on a struct are written before those on its
fields. In a scope, the scope's modules come after its provider's, and the scope's
fields and `#[provide]`s after its provider's `#[provide]`s.

`iter::<T>()` visits all the sources, in the same order: the exports of the imported
modules, then the `#[provide]`s. The last value is the provided one. Values are
created as they are reached, so `nth()` skips the factories of the values before.

```rust
use nject::{init, injectable, module, provider};

#[injectable]
#[module]
#[export(u16, 80)]
struct Http;

#[injectable]
#[provider]
#[provide(u16, 443)]
struct App(#[import] Http);

let app: App = init!();
assert_eq!(app.provide::<u16>(), 443);
assert_eq!(app.iter::<u16>().collect::<Vec<_>>(), [80, 443]);
```

Macros can't resolve types, so sources are matched by how their type is written:

- Sources written on different structs (each imported module, and the provider with
  its scopes) are merged by type name, ignoring paths (`&'prov dyn crate::Greeter` and
  `&'prov dyn Greeter` are merged). They must be the same type: otherwise, compilation
  fails with "are different types given with the same name". Give one of them a
  distinct name with a type alias (ex: `pub type HttpConfig = http::Config;`).
- Sources written on the same struct are merged by written type: a module can export
  both `db::Config` and `http::Config`, but the same type written with two paths
  (ex: `Config` and `crate::Config`) conflicts.
- The generic args of an import and `Self` are written where the module is imported:
  a module's exports using them are merged by name with its other exports (ex: `Vec<T>`,
  imported as `Module<crate::Config>`, and `Vec<Config>`).
- The order of trait object bounds doesn't matter (`dyn Greeter + Send` and
  `dyn Send + Greeter` are merged).
- A type alias is a different name, and so is an associated type (ex: `T::Item`). To
  merge an associated type with the type it resolves to, make it a generic parameter of
  the module, given where the module is imported.
- Sources of a type must use the same lifetimes: `&'static Config` and `&'prov Config`
  conflict (`'prov` can be `'static`).

A source can't wrap another source of the same type (ex: to add logging to an exported
`Box<dyn Greeter>`): a source asking for the type it gives gets the selected source.
When that's itself, it's a cycle. Have the decorator ask for the implementation it
wraps (ex: `#[provide(Box<dyn Greeter>, |inner: GreeterOne| Box::new(Logged(inner)))]`),
or give the decorated value its own type.

### Use all the values of a type

Import `All` from `nject` and use `All<T>` as a factory input. It gets an
[`Iter`](https://docs.rs/nject/latest/nject/struct.Iter.html) over every value of `T`,
like `iter::<T>()`. It works in the factories of `#[inject]`, `#[provide]`, `#[export]`,
`#[lazy]` and scope fields.

```rust
use nject::{All, init, injectable, module, provider};

#[injectable]
#[module]
#[export(u16, 80)]
struct HttpModule;

#[injectable]
struct Ports(#[inject(|ports: All<u16>| ports.collect())] Vec<u16>);

#[injectable]
#[provider]
#[provide(u16, 443)]
#[provide(usize, |ports: All<u16>| ports.len())]
struct Provider(#[import] HttpModule);

let provider: Provider = init!();
assert_eq!(provider.provide::<Ports>().0, [80, 443]);
assert_eq!(provider.provide::<usize>(), 2);
```

A factory can't iterate over the type it gives: its own value would be one of them,
so it fails to compile. Give the result another type (ex: `Ports` above). `All` is
recognized by its name: to request a type of your own named `All`, qualify it (ex:
`self::All<T>`).

## Build a provider in stages

Give the provider `#[injectable]` as well as `#[provider]` to create it with `init!()`,
with the modules it imports. When creating a module requires the exports of another
module, list the modules in `init!`, dependencies first: each is created from the
exports of the modules listed before it. The listed modules are only used to create
the modules after them and the provider, which creates its own instance of each
module it imports.

When a module keeps references to the exports of another module, use the block form,
which keeps the modules listed before it alive in the enclosing scope. List the module
with an elided or named lifetime (ex: `PortModule<'_>` or `PortModule<'a>`). Only the
first listed module can have a `'static` lifetime.

```rust
use nject::{init, injectable, module, provider};

#[injectable]
struct Config {
    #[inject(5432)]
    port: u16,
}

#[injectable]
#[module]
struct ConfigModule {
    #[export]
    config: Config,
}

struct Pool {
    port: u16,
}

#[injectable]
#[module]
struct PoolModule {
    // Created from the export of `ConfigModule`.
    #[inject(|config: &'prov Config| Pool { port: config.port })]
    #[export]
    pool: Pool,
}

#[injectable]
#[module]
#[export(u16, self.0.port)]
// Keeps a reference to the export of `ConfigModule`.
struct PortModule<'a>(&'a Config);

#[injectable]
#[provider]
struct Provider(#[import] PoolModule);

#[injectable]
#[provider]
struct BorrowingProvider<'a>(#[import] PortModule<'a>);

let provider: Provider = init!(ConfigModule, PoolModule);
assert_eq!(provider.provide::<&Pool>().port, 5432);

init! {
    let borrowing: BorrowingProvider = ConfigModule, PortModule<'_>;
}
assert_eq!(borrowing.provide::<u16>(), 5432);
```

A block can declare several values. Omit `=` and the module list to create a value
from scratch, like `init!()`.

## Scope a dependency

A scope borrows its provider and adds values for one unit of work. Pass runtime data
with `#[arg]`. The other scope fields are created once per scope: by the provider, or
by their factory (ex: `#[scope(#[inject(|config: &Config| Session::new(config))] Session)]`).
A factory gets the scope fields before it that are shared references of the same type,
its elided lifetimes being the scope's (ex: `|request: &Request|` gets the arg
`&'scope Request`), and what the provider gives for its other inputs.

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
attribute with the same name to add fields. A scope can import modules
(`#[scope(#[import] Module)]`), provides itself (ex: `&'a AppRequestScope<'a>`, to
resolve values later), and derefs to its provider.

A scope also gives what its provider's `#[provide]` attributes give, with what the
scope adds. In a scope, `self` is the scope: `self.provide()`, `self.iter()`, the
factory inputs and code taking `self` as a provider resolve with the scope, while the
provider's methods stay available. Field accesses (ex: `self.field`) and `Self` are the
provider's.

```rust
use nject::{Iterable, init, injectable, module, provider};

trait Plugin {
    fn name(&self) -> &str;
}

#[injectable]
struct Audit;
impl Plugin for Audit {
    fn name(&self) -> &str {
        "audit"
    }
}

#[injectable]
#[module]
#[export(&'prov dyn Plugin, &self.0)]
struct AuditModule(Audit);

#[injectable]
struct Metrics;
impl Plugin for Metrics {
    fn name(&self) -> &str {
        "metrics"
    }
}

#[injectable]
#[module]
#[export(&'prov dyn Plugin, &self.0)]
struct MetricsModule(Metrics);

#[injectable]
#[provider]
#[provide(String, format!("{}: {}", self.app, plugin_names(self)))]
#[scope(#[import] MetricsModule)]
struct App {
    #[inject("app")]
    app: &'static str,
    #[import]
    audit: AuditModule,
}

fn plugin_names<'prov>(provider: &'prov impl Iterable<'prov, &'prov dyn Plugin>) -> String {
    provider.iter().map(|p| p.name()).collect::<Vec<_>>().join(", ")
}

let app: App = init!();
assert_eq!(app.provide::<String>(), "app: audit");
assert_eq!(app.scope().provide::<String>(), "app: audit, metrics");
```

Limitations:

1. An `#[arg]` is given to the scope method: it can't have a factory, and a factory
   can only get the fields before it that are shared references. A field holding an
   owned value is moved into the scope.
1. A scope field's factory can't use `self`: a scope is also `#[injectable]`, and
   injecting it runs the factory where there is no `self`. Take what it needs as factory
   inputs. A `#[lazy]` factory can: its `self` is the scope.
1. A provider's `#[provide]` whose factory inputs are only given by a scope is only
   available in the scope. Its value must still compile for the provider: what it uses
   besides its factory inputs (ex: `self.provide()`) can't be only provided by a scope.
1. In a scope, `self` converts to the provider only where Rust applies deref (ex: method
   calls, arguments typed as the provider). Where a type is inferred from `self`, it is
   the scope's: name the provider with `Self` if the scope doesn't fit (ex:
   `Self::clone(self)` rather than `self.clone()`).

## Cache a value on first use

Put `#[lazy]` on a `Lazy<T>` field to inject `T` on the first request for `&T`, or
the first iteration reaching it. Use `#[lazy(|config: &Config| Pool::new(config))]`
for a custom factory, in which `self` is the struct holding the field. `init!()`
creates the empty field; when creating the struct by hand, use `Lazy::uninit()`, or
give the value with `Lazy::initialized(value)`.

The field owns the value. On a provider, its scopes share it; on a module, it is
exported, after the exports written on the struct; on a scope (ex:
`#[scope(#[lazy(|| Session::new())] Lazy<Session>)]`), each scope creates its own. The
factory gets its inputs from the provider owning the field, even if a scope requests
the value first. If the factory panics, the next request retries.

```rust
use nject::{Lazy, init, injectable, module, provider};

struct Pool {
    port: u16,
}

#[injectable]
#[module]
struct CacheModule {
    // Exported: created from the provider importing the module.
    #[lazy(|port: u16| format!("cache:{port}"))]
    url: Lazy<String>,
}

#[injectable]
#[provider]
#[provide(u16, 5432)]
struct App {
    #[import]
    cache: CacheModule,
    #[lazy(|port: u16| Pool { port })]
    pool: Lazy<Pool>,
}

let app: App = init!();
assert!(app.pool.get().is_none());
let pool: &Pool = app.provide();
assert_eq!(pool.port, 5432);
assert!(std::ptr::eq(pool, app.provide::<&Pool>()));
assert_eq!(app.provide::<&String>(), "cache:5432");
```

`Lazy<T>` is single-threaded: a provider containing it isn't `Sync`. To share a
provider between threads, use `LazyLock<T>` instead: the first thread requesting the
value creates it while the others wait. It needs the `std` feature, on by default.

Limitations:

1. A module whose lazy factories take inputs (or with a bare `#[lazy]`) must be
   imported by value: a module imported by reference may be shared by providers giving
   different dependencies. Imported by reference, its lazy values fail to compile where
   they are requested, with "cannot provide `&T`". A factory without inputs (ex:
   `#[lazy(|| Pool::new(&self.config))]`) can be borrowed. `init!` borrows the modules
   it lists to create the modules after them: those can't get such lazy values.
1. A module's lazy fields are exported like the exports written on the struct: their
   type must be at least as visible as the module. To export a type private to the
   module, use `#[export]` on a field, whose value is created with the module.
1. A lazy field can't give a generic parameter (ex: `Lazy<T>` on `App<T>`): like a
   `#[provide]` field of that type (see [Swap implementations](#swap-implementations)),
   its implementation would overlap with the one for injectable types. Wrap the value
   in a type of your own (ex: `Lazy<Wrapper<T>>`).
1. A struct with lazy fields can't be both a module and a provider: its values would
   be created by the providers importing it, and by itself.
1. Cycles between lazy values through their factory inputs are rejected at compile
   time. Through the body of a factory (ex: `self.provide()`), they aren't detected: a
   `LazyLock` requested by its own factory panics, and a `Lazy` panics if the nested
   request creates the value, else overflows the stack. Two `LazyLock`s whose factories
   request each other, first requested by different threads, wait for each other
   forever, as with `std::sync::LazyLock`.
1. The type of a `#[lazy]` field is recognized by its name, `Lazy` or `LazyLock`: a
   type alias of one of them isn't.

## Work with generic providers

Use `Provider<'p, T>` when a function needs one value, or `Iterable<'p, T>` when it
needs all the sources of a type. This keeps the caller independent of the concrete
application and moves the type check to where the provider is known.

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

For deferred construction, an injectable can store `&'a dyn Provider<'a, Job>` and
call `provide()` each time it needs a `Job`. Unlike `Lazy<Job>`, this doesn't cache
the result.

```rust
use nject::{injectable, provider};

#[injectable]
struct Job(#[inject(123)] i32);

#[injectable]
struct Scheduler<'a> {
    jobs: &'a dyn nject::Provider<'a, Job>,
}

#[provider]
struct App;

let scheduler = App.provide::<Scheduler>();
assert_eq!(scheduler.jobs.provide().0, 123);
```

## Troubleshooting

**"Cannot provide `T`."** Check the requested type first: a bare `#[provide]` or
`#[export]` on a field gives `&T`, not `T`. Public types are exported on the module
struct, not on a field. A module created from the exports of another module needs both
listed in `init!`, dependencies first. The lazy values of a module whose factories take
inputs are only given when it is imported by value. In generic code, add a `Provider` or
`Iterable` bound for the requested type.

**"Cannot find macro `Name`."** `#[module]` declares a macro with the struct's name,
which the provider calls. Import the module through the name of its struct (or a `use`
of it), not a type alias, and check that it has `#[module]`.

**"Recursion limit reached."** Each import nests a macro call: a provider imports up to
about 120 modules, scopes included. Raise the limit at the root of the crate declaring
the provider (ex: `#![recursion_limit = "256"]`).

**"Conflicting implementations."** Two sources of a type are written two ways on the
same struct (ex: `Config` and `crate::Config`, or a type and its alias), or with
different lifetimes (`&'static Config` and `&'prov Config`). A type can't be both
exported on a module struct and `#[injectable]`, nor exported on a module field and
given by a `#[provide]`.

**"Type annotations needed: cannot satisfy `ProvideInput`."** Factory inputs of the same
struct name a type with lifetimes written two ways, one of them hidden (ex: `View` and
`View<'_>` for a `View<'a>`): macros can't tell they are the same type. Write them the
same way.

**"Overflow evaluating the requirement."** Check for a dependency cycle through
factory inputs before raising the crate's `recursion_limit`: a factory requesting its
own output, directly or through other types.

**A stack overflow at runtime.** Cycles through the body of a factory aren't detected:
a body calls its own `#[provide]` when it iterates over its type (ex:
`#[provide(u32, self.iter::<u32>().sum())]`), or provides it while being the selected
source (ex: `#[provide(u32, self.provide::<u32>() + 1)]`). Declare the dependencies as
factory inputs, which are checked at compile time, and give a combined value another
type.

**A reference doesn't live long enough.** In `#[provide]` and `#[export]`, `&Config`
means `&'prov Config`, tied to the provider borrow. An explicit `&'a Config` can be
requested for as long as `'a`, so it can't be requested through a bound for every
borrow (ex: `for<'p> P: Provider<'p, &'p Config>`) unless `'a` is `'static`. The same
goes, unless the module's generic args are `'static`, for an export borrowing a generic
parameter of its module (ex: `#[export(&'prov T, &self.0)]`), and for the field exports
of a generic module. Iterating a source with an explicit lifetime names it (ex:
`iter::<&'a Config>()` or `All<&'a Config>`).
The macros reserve `'prov` for the provider borrow and `'scope` for scopes.
