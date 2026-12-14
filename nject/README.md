<div align="center">
  <h1>nject</h1>
</div>
<div align="center">
  <!-- Build status -->
  <a href="https://github.com/nicolascotton/nject">
    <img src="https://github.com/nicolascotton/nject/workflows/Rust/badge.svg" />
  </a>
  <!-- Crates version -->
  <a href="https://crates.io/crates/nject">
    <img src="https://img.shields.io/crates/v/nject.svg"
    alt="Crates.io version" />
  </a>
  <!-- Downloads -->
  <a href="https://crates.io/crates/nject">
    <img src="https://img.shields.io/crates/d/nject.svg"
      alt="Download" />
  </a>
  <!-- docs -->
  <a href="https://docs.rs/nject">
    <img src="https://img.shields.io/badge/docs-latest-blue.svg"
      alt="docs.rs docs" />
  </a>
</div>
<br />

Simple zero cost dependency injection library made for rust
## Install
`nject` needs a nightly Rust toolchain (ex: `channel = "nightly"` in a `rust-toolchain.toml`): it
compares types at compile time, with features that aren't stable yet. Your crates don't need to
enable them. Add the following to your `Cargo.toml`:
```toml
[dependencies]
nject = "1.0.0-alpha.1"
```
`nject` supports `no_std` with the default features.

## Why `nject`?
- **Zero cost**: Using this library is equivalent to manually injecting your dependencies as shown in the [benchmarks](https://github.com/nicolascotton/nject/tree/main/examples/benchmark).
- **Compile time only**: If configured incorrectly, `nject` will fail at compile time.

## Use cases
### Removes the need to specify dependencies across your modules
```rust
use nject::{injectable, provider};

#[injectable]
struct DepOne;

#[injectable]
struct DepTwo {
    dep: DepOne,
}

#[injectable]
struct Facade {
    dep: DepTwo,
}

#[provider]
struct Provider;

fn main() {
    let _facade: Facade = Provider.provide();
}
```
#### Limitations
1. With Rust's default recursion limit, dependency chains of about 115 levels compile without a recursion warning. The current nightly warns for deeper chains and rejects chains beyond about 125 levels. For a deeper acyclic chain, raise the limit at the crate root (ex: `#![recursion_limit = "256"]`). If a factory's inputs lead back to its own output, the same "overflow evaluating the requirement" error indicates a cycle: increasing the limit won't fix it.
### Works with lifetimes - enables shared dependencies
```rust
use nject::{injectable, provider};

struct DepOne;

#[injectable]
struct Facade<'a> {
    dep: &'a DepOne,
}

#[provider]
struct Provider {
    #[provide]
    shared: DepOne,
}

fn main() {
    let provider = Provider { shared: DepOne };
    let _facade: Facade = provider.provide();
}
```
In the types of `#[provide]` and `#[export]` attributes, `'prov` is the borrow of the provider (ex: `#[provide(&'prov DepOne, &self.shared)]`), and elided lifetimes default to it (ex: `#[provide(&DepOne, &self.shared)]`). It is reserved: nject structs can't declare a lifetime named `'prov`.
### Works with dyn traits
```rust
use nject::{injectable, provider};
use std::rc::Rc;

trait Greeter {
    fn greet(&self);
}

#[injectable]
struct GreeterOne;

impl Greeter for GreeterOne {
    fn greet(&self) {
        println!("Greeting");
    }
}

#[injectable]
struct Facade<'a> {
    boxed_dep: Box<dyn Greeter>,
    ref_dep: &'a dyn Greeter,
    rc_dep: Rc<dyn Greeter>,
}

#[provider]
#[provide(Box<dyn Greeter>, |greeter: GreeterOne| Box::new(greeter))]
struct Provider {
    #[provide(dyn Greeter)]
    greeter: GreeterOne,
    #[provide(Rc<dyn Greeter>, |x| x.clone())]
    rc_greeter: Rc<GreeterOne>,
}

fn main() {
    let provider = Provider { 
        greeter: GreeterOne,
        rc_greeter: Rc::new(GreeterOne),
    };
    let _facade: Facade = provider.provide();
}
```
### Works with generics
```rust
use nject::{injectable, provider};

#[injectable]
struct DepOne;

#[injectable]
struct Facade<T> {
    dep: T,
}

#[provider]
struct Provider;

fn main() {
    let _facade: Facade<DepOne> = Provider.provide();
}
```
### Works with generic providers
```rust
use nject::{injectable, provider};

trait Greeter {
    fn greet(&self);
}

#[injectable]
struct DevGreeter;

impl Greeter for DevGreeter {
    fn greet(&self) {
        println!("Greeting Dev");
    }
}

#[injectable]
struct ProdGreeter;

impl Greeter for ProdGreeter {
    fn greet(&self) {
        println!("Greeting production");
    }
}

#[injectable]
struct Facade<'a> {
    dep: &'a dyn Greeter,
}

#[provider]
struct Provider<'a, T: Greeter>(#[provide(dyn Greeter)] &'a T);

fn main() {
    let _dev_facade: Facade = Provider(&DevGreeter).provide();
    let _prod_facade: Facade = Provider(&ProdGreeter).provide();
}
```
#### Limitations
1. A provider with sources (`#[provide]`s or imports) is meant to be requested with specified types: it chooses between its sources by comparing types, which must be known. In generic code, a request needs a bound when its type, or the type of a source, uses a generic parameter: ex: a method of `Provider<T>(#[provide] T)` requesting `Dep`, unrelated to `T`, from `&'prov self` needs `where Self: nject::Provider<'prov, Dep>` (`nject::Iterable` to iterate). The bound is checked where the types are known. The same goes for a provider importing a generic module (`#[import] M` or `#[import] Module<T>`). Without the bound, compilation fails. A source given as a trait object (ex: `#[provide(dyn Greeter)] &'a T`, as above) has a type without the parameter: only the requests whose type uses it then need a bound.
1. A reference given with a lifetime of the provider or of a module (ex: `#[provide(&'a Config, self.config)]`) can be requested for as long as that lifetime, even beyond the provider borrow (ex: `fn config<'a>(provider: &Provider<'a>) -> &'a Config`). So it can't be requested through a bound for every provider borrow (ex: `for<'p> P: nject::Provider<'p, &'p Config>`), unless that lifetime is `'static`. Given with the borrow (`&'prov Config`, or `&Config`), it can't outlive the borrow, but can be requested through such bounds. So can the values created from it with a factory input (ex: `|config: &Config| ...`), which asks for it for the borrow.
### Easily inject non-injectable dependencies
```rust
use nject::{inject, injectable, provider};

#[inject(Self { non_injectable_value: 123 })]
struct InjectableFromInjectAttr {
    non_injectable_value: i32,
}

struct NonInjectable {
    non_injectable_value: i32,
}

#[inject(|injectable_dep: InjectableFromInjectAttr| Self { 
    non_injectable_value: injectable_dep.non_injectable_value + 10, 
    injectable_dep 
})]
struct PartiallyInjectable {
    non_injectable_value: i32,
    injectable_dep: InjectableFromInjectAttr
}

#[injectable]
struct Facade {
    dep_from_injected: InjectableFromInjectAttr,
    dep_from_partial_inject: PartiallyInjectable,
    #[inject(NonInjectable { non_injectable_value: 456 })]
    dep_from_inject_attr: NonInjectable,
    #[inject(InjectableFromInjectAttr { non_injectable_value: 789 })]
    dep_from_inject_attr_override: InjectableFromInjectAttr,
    #[inject(|injectable_dep: InjectableFromInjectAttr| PartiallyInjectable {
        non_injectable_value: 111, 
        injectable_dep 
    })]
    dep_from_partial_inject_attr_override: PartiallyInjectable,
}

#[provider]
struct Provider;

fn main() {
    let _facade = Provider.provide::<Facade>();
}
```

### Use modules to export their fields
```rust
use nject::{init, injectable, provider};

mod sub {
    use nject::{injectable, module};
    use std::rc::Rc;

    trait Greeter {
        fn greet(&self) -> &str;
    }

    #[injectable]
    struct GreeterOne;

    impl Greeter for GreeterOne {
        fn greet(&self) -> &str {
            "One"
        }
    }

    #[injectable]
    struct InternalType(#[inject(123)] i32); // Not visible outside of module.

    struct Ref<T>(Rc<T>);

    #[injectable]
    pub struct Facade<'a> {
        hidden: &'a InternalType,
        hidden_dyn: &'a dyn Greeter,
        hidden_ref: Ref<InternalType>,
    }

    #[injectable]
    #[module]
    pub struct Module {
        // Field exports share the fields, or values created from them.
        #[export]
        hidden: InternalType,
        #[export(dyn Greeter)]
        hidden_dyn: GreeterOne,
        #[inject(|x: InternalType| Rc::new(x))]
        #[export(Ref<InternalType>, |x| Ref(x.clone()))]
        hidden_rc: Rc<InternalType>,
    }
}

#[injectable]
#[provider]
struct Provider {
    #[import]
    sub_mod: sub::Module,
}

fn main() {
    let provider: Provider = init!();
    let _facade = provider.provide::<sub::Facade>();
}
```
Field exports can be any type, including types of other crates and generic parameters. Like [struct exports](#use-modules-to-export-dependencies), they are provided and iterated, and can name private types: a type only needs to be visible where the module declares its export, not where the provider imports the module.

### Compose modules and import multiple instances
Each `#[import]` field identifies a separate source. The same module type can appear several times, including in both a provider and its scopes. Iteration visits the instances in import order, `provide()` uses the last match, and decorators resolve relative to their own instance. Each owned instance keeps its own lazy values.

Inside a module, `#[import]` makes a child available to later fields and to the module's export factories. Add `#[export]` to forward the child's exports to the caller. Forwarded children come first, in import order, followed by the module's own exports. The caller only sees the public exports, even across crates.

```rust
use nject::{module, provider};

#[module]
#[export(u16, self.0)]
struct Port(u16);

#[module]
#[export(&str, self.0)]
struct Host(&'static str);

#[module]
#[export(String, |host: &str, port: u16| format!("{host}:{port}"))]
struct Endpoint {
    #[import] host: Host,             // private
    #[import] #[export] port: Port,   // forwarded
}

#[provider]
struct App(#[import] Endpoint, #[import] Endpoint);

let app = App(
    Endpoint { host: Host("primary"), port: Port(5432) },
    Endpoint { host: Host("replica"), port: Port(5433) },
);
assert_eq!(app.iter::<String>().collect::<Vec<_>>(), ["primary:5432", "replica:5433"]);
assert_eq!(app.provide::<u16>(), 5433);
```

An export's single-value inputs check the module's imports before the importing provider. A child resolves its own factories in its immediate parent, so it can depend on sibling modules. Supply dependencies needed by a child at that boundary. The separate list of temporary modules in `init!(...)` still requires distinct module types.

### Use modules to export dependencies
```rust
use nject::{init, injectable, provider};

mod sub {
    use nject::{injectable, module};
    use std::rc::Rc;

    pub trait Greeter {
        fn greet(&self) -> &str;
    }

    #[injectable]
    struct GreeterOne;

    impl Greeter for GreeterOne {
        fn greet(&self) -> &str {
            "One"
        }
    }

    #[injectable]
    pub struct Facade<'a> {
        public_box: Box<dyn Greeter>,
        public_rc: Rc<dyn Greeter>,
        public_i32: &'a i32,
    }

    #[injectable]
    #[module]
    // Struct exports create their values, from the module and other dependencies.
    // Types are resolved where the module is defined.
    #[export(Box<dyn Greeter>, |x: GreeterOne| Box::new(x))]
    #[export(Rc<dyn Greeter>, self.public.clone())]
    #[export(&'prov i32, &123)]
    pub struct Module {
        #[inject(|x: GreeterOne| Rc::new(x))]
        public: Rc<dyn Greeter>,
    }
}

#[injectable]
#[provider]
struct Provider {
    #[import]
    // Imports can be owned or borrowed, including through an alias such as `type Shared<'a> = &'a Module`.
    sub_mod: sub::Module,
}

fn main() {
    let provider: Provider = init!();
    let _facade = provider.provide::<sub::Facade>();
}
```
`#[cfg]` and `#[cfg_attr]` on fields apply to injection, exports and provides. Disabled fields don't need their types or dependencies to be installed. To conditionally add a scope field, put `#[cfg_attr(condition, scope(...))]` on the provider.

When several sources give a type, the last one written wins: a provider uses its last `#[provide]` of the type, otherwise the last export of the type in the last module exporting it (in import order), otherwise the type as an injectable. Attributes on a struct are written before those on its fields. In a scope, the scope's modules come after its provider's, and the scope's fields and `#[provide]`s after its provider's `#[provide]`s, whatever the order of the attributes. Iteration returns every source of the type except the injectable, in the same order: the exports of the imported modules, then the `#[provide]`s, so the last value is the provided one.

A source can wrap the one it replaces: a factory input asking for the type its source gives gets the previous source of that type (ex: `#[provide(Box<dyn Greeter>, |inner: Box<dyn Greeter>| Box::new(Logged(inner)))]`). For a `#[provide]`, that's the `#[provide]`s written before it, then the exports of the imported modules. For an `#[export]`, it's the exports written before it in its module, then the exports of the modules imported (or listed in `init!`) before its module. Without a previous source, the value is injected, or, for what a struct gives to its own fields, given by the provider creating it. Its other inputs, and their dependencies, get the last source of their type.

A `#[provide]` body using `self` resolves from its position. Asking for the type it gives, directly or through what it requests (ex: an injectable created with that type), it gets the previous source too (ex: `#[provide(u32, self.provide::<u32>() + 1)]`), and iterating over that type gives the sources before it (ex: `#[provide(u32, self.iter::<u32>().sum())]`). Its requests only reach the `#[provide]` bodies using `self` written before it, so that no body can call itself back: otherwise, compilation fails. `self` derefs to the provider: its fields and methods stay available, and it converts to `&Provider`.
#### Limitations
1. Cycles through code reaching a provider by its own type aren't detected: its methods (ex: `self.total()`, where `total` iterates over the `u32`s), functions taking it (ex: `fn total(provider: &Provider)`), or a reference to it, or to one of its scopes, that a value requests while being created (ex: in an `#[inject]` factory). They compile, and overflow the stack or hang at runtime. Requests through `self`, factory inputs, and generic code taking `self` as a provider (ex: `impl nject::Iterable<'prov, u32>`) are checked.
1. In a `#[provide]` body, `self` converts to the provider only where Rust applies deref (ex: method calls, arguments typed as the provider), and formats as the provider. Elsewhere, write `self as &Self`: to give the provider as a trait object (ex: `#[provide(&'prov dyn Greeter, self as &Self)]`), to match it against a pattern (ex: `let Self(a, b) = self as &Self;`), or where a type is inferred from it (ex: `describe(self as &Self)` if only the provider implements what `describe` requires; `Self::clone(self)` rather than `self.clone()`, which clones a reference).

### Request all values or the previous value in a factory

`All<T>` and `Previous<T>` are factory syntax; no imports are needed. `All<T>` binds a lazy, double-ended iterator over the resolving provider's sources of `T`, in `iter()` order. It doesn't allocate a collection. As with `iter()`, at least one source must exist. It includes every matching source, so collecting the factory's own output this way creates a cycle. For an aggregation over earlier sources of the same type, use `self.iter::<T>()` in a `#[provide]` body.

`Previous<T>` on a struct-level `#[provide]` or `#[export]` explicitly requests the source being wrapped. `T` must be the factory's output type, including through aliases. The ordinary same-type input still works.

```rust
use nject::provider;

#[provider]
#[provide(u32, 2)]
#[provide(u32, |value: Previous<u32>| value * 3)]
#[provide(String, |numbers: All<u32>| numbers.sum::<u32>().to_string())]
struct App;

assert_eq!(App.provide::<u32>(), 6);
assert_eq!(App.provide::<String>(), "8");
```

`All<T>` also works in `#[inject]`, `#[export]` and `#[lazy]` factories. While constructing fields, iteration uses the outer provider, not the partially constructed struct. Struct factories taking `All<T>` are available after construction, like bodies that iterate via `self`.

### Use generic modules
Imported modules can also be provider parameters—including multiple generic imports, mixed concrete and generic imports, or generic imports combined with scoped imports (ex: `#[provider] struct App<A, B>(#[import] A, #[import] B);`).
```rust
use nject::{init, injectable, provider};

mod sub {
    use nject::{injectable, module};

    #[injectable]
    struct Repeat(#[inject(3)] usize); // Not visible outside of module.

    #[injectable]
    #[module]
    // Generic parameters can be used in struct exports.
    #[export(Vec<T>, |x: T| vec![x; self.repeat.0])]
    pub struct Module<T: Clone> {
        // Field exports don't need to use the generic parameters. When the module is
        // imported with several generic args, they come from the last import.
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

fn main() {
    let provider: Provider = init!();
    assert_eq!(provider.provide::<Vec<i32>>(), vec![7, 7, 7]);
}
```

### Use modules to export multiple implementations of a type
```rust
use nject::{init, injectable, provider};

mod one {
    use super::Greeter;
    use nject::{injectable, module};

    #[injectable]
    struct GreeterOne;

    impl Greeter for GreeterOne {
        fn greet(&self) -> &str {
            "One"
        }
    }

    #[injectable]
    #[module]
    // The exported trait can remain private even on a public module.
    #[export(&'prov dyn Greeter, &self.greeter)]
    pub struct OneModule {
        greeter: GreeterOne,
    }
}

mod two {
    use super::Greeter;
    use nject::{injectable, module};

    #[injectable]
    struct GreeterTwo;

    impl Greeter for GreeterTwo {
        fn greet(&self) -> &str {
            "Two"
        }
    }

    #[injectable]
    #[module]
    pub struct TwoModule {
        // Exports of the same type are merged, whatever the path or alias naming it, on the
        // struct or on a field.
        #[export(dyn Greeter)]
        greeter: GreeterTwo,
    }
}

trait Greeter {
    fn greet(&self) -> &str;
}

struct GreeterThree;

impl Greeter for GreeterThree {
    fn greet(&self) -> &str {
        "Three"
    }
}

#[injectable]
#[provider]
// Iterated after the exports of the imported modules, and provided as the last source.
#[provide(&'prov dyn Greeter, &GreeterThree)]
struct Provider {
    #[import]
    one: one::OneModule,
    #[import]
    two: two::TwoModule,
}

fn main() {
    let provider: Provider = init!();
    let greetings = provider.iter::<&dyn Greeter>()
        .map(|g| g.greet())
        .collect::<Vec<_>>();
    let greeter = provider.provide::<&dyn Greeter>();

    assert_eq!(greetings, vec!["One", "Two", "Three"]);
    assert_eq!(greeter.greet(), "Three");
}
```
#### Limitations
1. Exports and `#[provide]`s of shared references can shorten their outer lifetime: `&'static Config` and `&'prov Config` can be provided or iterated together on a stack provider. An alias hiding the outer reference, or a lifetime inside a wrapper such as `Cell<&'a Config>`, still requires matching lifetimes. No lifetime can be extended.

### Create fields from the fields before them
The fields of a provider, a module or a scope are created in order. Those after its sources (its imported modules, and the fields it gives with `#[provide]` or `#[export]`) get the sources of the fields before them, then what the provider creating it gives, including their own dependencies. All the fields of a provider or a module get what it gives with `#[provide]` and `#[export]` attributes on the struct itself. A module imported after another can be created from its exports.
```rust
use nject::{init, injectable, module, provider};

struct ConnectionString(&'static str);

#[injectable]
struct Database {
    #[inject(|connection_string: &ConnectionString| connection_string.0.to_owned())]
    url: String,
}

#[injectable]
#[module]
#[export(u16, 5432)]
struct PortModule;

#[injectable]
#[module]
struct PoolModule {
    // Created from the export of `PortModule`, imported before it.
    #[inject(|port: u16| format!("pool:{port}"))]
    #[export]
    pool: String,
}

struct RequestId(u32);

#[injectable]
struct Handler(#[inject(|id: &RequestId, database: &Database| format!("{}@{}", id.0, database.url))] String);

#[injectable]
#[provider]
#[scope(#[arg] RequestId)]
#[scope(Handler)]
struct Provider {
    #[provide]
    #[inject(ConnectionString("postgres://localhost/app"))]
    connection_string: ConnectionString,
    // Created from the field above.
    #[provide]
    database: Database,
    #[import]
    port: PortModule,
    #[import]
    pool: PoolModule,
}

fn main() {
    let provider: Provider = init!();
    assert_eq!(provider.provide::<&Database>().url, "postgres://localhost/app");
    assert_eq!(provider.provide::<&String>(), "pool:5432");

    // A scope's fields are created from its fields before them, and from its provider.
    let scope = provider.scope(RequestId(7));
    assert_eq!(scope.provide::<&Handler>().0, "7@postgres://localhost/app");
}
```
A field whose type has lifetimes that no source gives (ex: `service: Service<'a>`) is created, with its dependencies, by the provider creating the struct, which outlives them. To create it from what the struct gives, give it a factory naming its lifetimes (ex: `#[inject(|logger: &'a Logger, config: &Config| Service { logger, port: config.port })]`, or in a scope, `#[scope(#[inject(|request: &'scope Request| Handler { request })] Handler<'scope>)]`).
#### Limitations
1. The fields don't get what the struct gives with `#[provide]` and `#[export]` attributes using `self`, on the struct or on its fields (ex: `#[provide(&'prov Dep, &self.dep)]`): the struct is only complete once all its fields are created.

### Initialize modules created from other modules
`init!()` creates a provider and the modules it imports from scratch: a module gets the exports of the modules imported before it. When creating a module requires the exports of a module that the provider doesn't import before it, list the modules in `init!`, dependencies first. When a module keeps references to the exports of another module, use the block form, which keeps the modules listed before it alive, and list the module with an elided or named lifetime (ex: `PortModule<'_>` or `PortModule<'a>`).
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

fn main() {
    let provider: Provider = init!(ConfigModule, PoolModule);
    assert_eq!(provider.provide::<&Pool>().port, 5432);

    init! {
        let borrowing: BorrowingProvider = ConfigModule, PortModule<'_>;
    }
    assert_eq!(borrowing.provide::<u16>(), 5432);
}
```
#### Limitations
1. The listed modules are only used to create the modules after them and the provider: the provider creates its own instance of each module it imports.
1. `init!` is meant to be called with specified types. In a generic function, the listed modules, and the value created from them, can't use its generic parameters (ex: `init!(M<T>)`): `init!` chooses between the exports of the modules by comparing types, which must be known. Otherwise, compilation fails with "type annotations needed". Without a list, `init!()` doesn't choose between exports: the value it creates, and the modules it imports, can use generic parameters.

### Use scopes to scope dependencies
```rust
use nject::{init, injectable, module, provider};

#[injectable]
struct ModuleDep;

#[injectable]
#[module]
struct ScopeModule {
    #[export]
    module_dep: ModuleDep,
}

#[injectable]
struct RootDep;

#[injectable]
struct ScopeDep;

#[injectable]
struct ScopeFacade<'a> {
    root_dep: &'a RootDep, 
    scope_dep: &'a ScopeDep,
    scope_module_dep: &'a ModuleDep,
}

#[injectable]
#[provider]
#[scope(ScopeDep)]
#[scope(#[import] ScopeModule)]
#[scope(other: #[arg] &'scope ScopeDep)]
#[scope(other: #[arg] &'scope ModuleDep)]
struct Provider(#[provide] RootDep);

fn main() {
    let provider: Provider = init!();
    let scope = provider.scope();
    let scope_facade = scope.provide::<ScopeFacade>();

    let other_scope = provider.other_scope(scope_facade.scope_dep, scope_facade.scope_module_dep);
    let _other_scope_facade = other_scope.provide::<ScopeFacade>();
}
```
A scope provides itself (ex: `&'a ProviderScope<'a>`, to resolve values later), and derefs to its provider (ex: `scope.method()`).

A scope also provides what its provider's `#[provide(Type, value)]` attributes give, with what the scope adds. In a scope, `self` is the scope, which derefs to its provider: `self.provide()`, `self.iter()`, the factory inputs and code taking `self` as a provider (ex: `plugin_names(self)` below) resolve with the scope, while the provider's methods stay available (ex: `self.method()`) and `self` converts to `&Provider`. Field accesses (ex: `self.field`, `self.0`) and `Self` are the provider's.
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
struct Metrics;
impl Plugin for Metrics {
    fn name(&self) -> &str {
        "metrics"
    }
}

#[injectable]
#[module]
#[export(&'prov dyn Plugin, &self.0)]
struct AuditModule(Audit);

#[injectable]
#[module]
#[export(&'prov dyn Plugin, &self.0)]
struct MetricsModule(Metrics);

fn plugin_names<'prov>(provider: &'prov impl Iterable<'prov, &'prov dyn Plugin>) -> String {
    provider.iter().map(|p| p.name()).collect::<Vec<_>>().join(", ")
}

#[injectable]
#[provider]
#[provide(&'prov Provider, self)]
#[provide(String, format!("{}: {}", self.app, plugin_names(self)))]
#[scope(#[import] MetricsModule)]
struct Provider {
    #[inject("app")]
    app: &'static str,
    #[import]
    audit: AuditModule,
}

fn main() {
    let provider: Provider = init!();
    let scope = provider.scope();
    assert!(std::ptr::eq(scope.provide::<&Provider>(), &provider));
    assert!(std::ptr::eq(scope.provide::<&ProviderScope>(), &scope));
    assert_eq!(provider.provide::<String>(), "app: audit");
    assert_eq!(scope.provide::<String>(), "app: audit, metrics");
}
```
#### Limitations
1. The body of a `#[provide]` is compiled for the provider and for each of its scopes: it can't request with `self` a type that only a scope gives (ex: `self.provide::<&RequestId>()`), even if the value is only requested on that scope. Declare it as a factory input instead (ex: `#[provide(String, |id: &RequestId| format!("request {}", id.0))]`): only the scopes giving it then give the value.
1. A field of a struct created from the fields before it (see [Create fields from the fields before them](#create-fields-from-the-fields-before-them)) only gets the scope (ex: `&'prov RootScope<'prov>`) when the scope's fields name `'scope` only as the lifetime of references (ex: `#[arg] &'scope Config`, also in tuples, arrays and slices), or when the field's type has a lifetime of the struct (ex: `handler: Handler<'a>`): nject can't tell whether a scope with another type naming `'scope` (ex: `#[arg] Request<'scope>`) can be lent for the shorter borrow creating the field.
### Create values on first use
A field of type `Lazy<T>` marked `#[lazy(factory)]` gives `&T`: its factory creates the value on the first request, and the requests after get the same value. A provider's lazy values are shared with its scopes, a module exports its own, and each scope creates its own. The factory gets its inputs from the provider holding the field, whatever requests the value first. Without a factory (`#[lazy]`), the value is injected.
```rust
use nject::{init, injectable, module, provider, Lazy};

struct Config {
    port: u16,
}

struct Pool {
    url: String,
}

struct Cache {
    size: usize,
}

#[injectable]
#[module]
struct CacheModule {
    #[lazy(|| Cache { size: 64 })]
    cache: Lazy<Cache>,
}

#[injectable]
#[provider]
#[scope(#[arg] u32)]
struct Provider {
    #[provide]
    #[inject(Config { port: 5432 })]
    config: Config,
    #[lazy(|config: &Config| Pool { url: format!("localhost:{}", config.port) })]
    pool: Lazy<Pool>,
    #[import]
    cache: CacheModule,
}

fn main() {
    let provider: Provider = init!();
    let scope = provider.scope(1);
    let pool: &Pool = scope.provide();
    assert_eq!(pool.url, "localhost:5432");
    assert!(std::ptr::eq(pool, provider.provide::<&Pool>()));
    assert_eq!(provider.provide::<&Cache>().size, 64);
}
```
#### Limitations
1. The fields created with a provider, a scope or a module, and the modules `init!` creates, don't get its lazy values: they only exist once it is complete. A field requesting `&T` gets it from the provider creating the struct if that provider gives one, and a field requesting `T` gets a new value.
1. Import a module by value if any of its lazy factories takes inputs (including bare `#[lazy]`). A borrowed module shares its cache across providers, so its lazy factories must take no inputs. They can read the module's own fields (ex: `#[lazy(|| Pool::new(&self.config))]`). A struct with lazy fields can't be both a provider and a module.
1. `Lazy<T>` uses `core::cell::OnceCell<T>` for single-threaded initialization. A provider containing a `Lazy<T>` isn't `Sync`, so you can't share a reference to it across threads.
1. On providers and scopes, `#[lazy]` and `#[provide]` bodies follow the same ordering rule: requests through `self` can only reach earlier bodies that use `self`, even through lazy factory inputs. Factory inputs can depend on other lazy values in either order when no such request is involved. Cycles through the provider's own methods can still cause a panic or stack overflow.
### Inject providers for post-creation value injection
```rust
use nject::{injectable, provider};

#[injectable]
struct Dep(#[inject(123)] i32);

#[injectable]
struct Factory<'a> {
    dep_provider: &'a dyn nject::Provider<'a, Dep>,
}

impl<'a> Factory<'a> {
    fn create_dep(&self) -> Dep {
        self.dep_provider.provide()
    }
}

#[provider]
struct Provider;

fn main() {
    let factory = Provider.provide::<Factory>();
    let _dep = factory.create_dep();
}
```

## Examples
You can look into the [axum](https://github.com/nicolascotton/nject/tree/main/examples/axum)/[actix](https://github.com/nicolascotton/nject/tree/main/examples/actix) example for a Web API use case or into the [Leptos](https://github.com/nicolascotton/nject/tree/main/examples/leptos) example for a Web App.
## Credits
- [Syn](https://github.com/dtolnay/syn) - [MIT](https://github.com/dtolnay/syn/blob/master/LICENSE-MIT) or [Apache-2.0](https://github.com/dtolnay/syn/blob/master/LICENSE-APACHE)
- [Quasi-Quoting](https://github.com/dtolnay/quote) - [MIT](https://github.com/dtolnay/quote/blob/master/LICENSE-MIT) or [Apache-2.0](https://github.com/dtolnay/quote/blob/master/LICENSE-APACHE)
- [Rust](https://github.com/rust-lang/rust) - [MIT](https://github.com/rust-lang/rust/blob/master/LICENSE-MIT) or [Apache-2.0](https://github.com/rust-lang/rust/blob/master/LICENSE-APACHE)
