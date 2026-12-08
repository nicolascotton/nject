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
1. With Rust's default recursion limit, dependency chains of about 40 levels with sources (`#[provide]` or imports), or 60 without sources, compile without a recursion warning. The current nightly warns for deeper chains and rejects chains beyond about 80 or 125 levels respectively. The dependencies of a field created from the fields before it (see [Create fields from the fields before them](#create-fields-from-the-fields-before-them)) reach about half these depths. For a deeper acyclic chain, raise the limit at the crate root (ex: `#![recursion_limit = "256"]`). If a factory's inputs lead back to its own output, the same "overflow evaluating the requirement" error indicates a cycle: increasing the limit won't fix it.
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
1. A provider with sources (`#[provide]`s or imports) is meant to be requested with specified types: it chooses between its sources by comparing types, which must be known. In generic code, a request needs a bound when its type, or the type of a source, uses a generic parameter. The bound is checked where the types are known: ex: a method of `Provider<T>(#[provide] T)` requesting `Facade<'prov, T>` from `&'prov self` needs `where Self: nject::Provider<'prov, Facade<'prov, T>>` (`nject::Iterable` to iterate). The same goes for a provider importing a generic module (`#[import] M` or `#[import] Module<T>`). Without the bound, compilation fails.
1. A reference given with a lifetime of the provider or of a module (ex: `#[provide(&'a Config, self.config)]`) can be requested for as long as that lifetime, even beyond the provider borrow (ex: `fn config<'a>(provider: &Provider<'a>) -> &'a Config`). So it can't be requested through a bound for every provider borrow (ex: `for<'p> P: nject::Provider<'p, &'p Config>`), unless that lifetime is `'static`. Given with the borrow (`&'prov Config`, or `&Config`), it can't outlive the borrow, but can be requested through such bounds.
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
#### Limitations
1. A provider imports each module once, including in its scopes. Importing a module again fails to compile, even through an alias, a re-export or generic args (ex: `App<M, M>` for `struct App<A, B>(#[import] A, #[import] B)`).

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
#### Limitations
1. When several sources give a type, the last one written wins: a provider uses its last `#[provide]` of the type, otherwise the last export of the type in the last module exporting it (in import order), otherwise the type as an injectable. Attributes on a struct are written before those on its fields. In a scope, the scope's modules come after its provider's, and the scope's fields and `#[provide]`s after its provider's `#[provide]`s, whatever the order of the attributes. Iteration returns every source of the type except the injectable, in the same order: the exports of the imported modules, then the `#[provide]`s, so the last value is the provided one.
1. A source can be decorated by a field after it, which gets the sources of the fields before it (see [Create fields from the fields before them](#create-fields-from-the-fields-before-them)). Otherwise, a source can't wrap another source of the same type (ex: to add logging to an exported `Box<dyn Greeter>`). When a source asks for the type it gives, it gets the selected source of the type, not the previous one. When it's the selected source itself, that's a cycle: rejected at compile time in its factory inputs (ex: `#[provide(u32, |inner: u32| inner + 10)]`), and a stack overflow at runtime in its body. Have the decorator ask for another type, such as the implementation it wraps (ex: `#[provide(Box<dyn Greeter>, |inner: GreeterOne| Box::new(Logged(inner)))]`), or give the decorated value its own type (ex: `#[provide(LoggedGreeter, |inner: Box<dyn Greeter>| LoggedGreeter(Logged(inner)))]`).
1. Cycles through the body of a `#[provide]` aren't detected: they compile, and overflow the stack at runtime. A body calls its own `#[provide]` when it iterates over its type (ex: `#[provide(u32, self.iter::<u32>().sum())]`), or provides it while being the selected source (ex: `#[provide(u32, self.provide::<u32>() + 1)]`), directly or through other types and functions (ex: `self.provide::<Doubled>()`, where `Doubled` is injected with the `u32`). Dependencies declared as factory inputs are checked instead: a cycle through them is rejected at compile time. To combine the values of a type, give the result another type (ex: `#[provide(Total, Total(self.iter::<u32>().sum()))]`).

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
The fields of a provider, a module or a scope are created in order. Those after its sources (its imported modules, and the fields it gives with `#[provide]` or `#[export]`) get what it gives with `#[provide]` and `#[export]` attributes on the struct itself and the sources of the fields before them, then what the provider creating it gives, including their own dependencies. A module imported after another can be created from its exports.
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
#### Limitations
1. Only the fields after the sources get what the struct gives with attributes on the struct itself: the others are created by the provider creating the struct. To give a value to all the fields, give it with the first field (ex: `#[provide(u16, |port| *port)] #[inject(5432)] port: u16`).
1. The fields don't get what the struct gives with `#[provide]` and `#[export]` attributes using `self` or `Self`, on the struct or on its fields (ex: `#[provide(&'prov Dep, &self.dep)]`): the struct is only complete once all its fields are created.
1. A type with lifetimes that no source gives, for a field after the sources or for a factory input not naming the provider borrow (ex: `facade: Facade<'a>`, or a generic field given `Repository<'a>`), is created by the provider creating the struct: it borrows that provider for those lifetimes, so its dependencies don't get the fields before it. A field can't get a reference that the struct gives for the provider borrow either, from a field before it (ex: `config: &'a Config` after `#[provide] config: Config`) or from an attribute on the struct (ex: `#[provide(&Config, &CONFIG)]`, unlike `&'static Config`): it gets what the provider creating the struct gives.
1. The fields after the sources, and their factory inputs, get a reference given with a lifetime of a provider or of a module (ex: from `#[provide] config: &'a Config`) for that lifetime. The types injected for them get it for the borrow of the provider only: they can't request it for longer (ex: `#[inject(|config: &'static Config| ...)]` on such a type, from a provider created with `'static`).
1. A struct whose fields get the fields before them is created by providers created by nject: `#[provider]`s, their scopes and `init!`. A hand-written `Provider` can't create it, as it can't tell its sources apart from the values it injects. For the same reason, the fields after the sources, and their dependencies, can't be of a type that implements `Injectable` for a specific provider only (ex: `impl<'prov> Injectable<'prov, MyProvider> for Value`).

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
1. A typed factory input can come from the scope alone: then the factory can be requested on the scope but not on the root. The factory body itself must type-check in both places; declare scope-only dependencies as inputs rather than calling `self.provide()` for them in the body.
1. In a scope, `self` converts to the provider only where Rust applies deref (ex: method calls, arguments typed as the provider). Where a type is inferred from `self`, it is the scope's: name the provider with `Self` if the scope doesn't fit (ex: `Self::clone(self)` rather than `self.clone()`, which clones the reference to the scope; `describe::<Self>(self)` rather than `describe(self)` if only the provider implements what `describe` requires).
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
