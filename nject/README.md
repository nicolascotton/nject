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
Add the following to your `Cargo.toml`:
```toml
[dependencies]
nject = "0.7"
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

A shared reference given by a `#[provide]` is also given for any shorter lifetime (ex: `#[provide(&'static str, "name")]` for a `Facade<'a>(&'a str)`). A `#[provide]` on a field holding a mutable reference gives a shared reference to its value.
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
1. A field whose type is a generic parameter can't be provided as is (`#[provide] T`): the generated implementation for `&T` overlaps with the one for injectable types, because a downstream crate could implement `Injectable` for a reference to its own type. Provide it as a trait object instead (ex: `#[provide(dyn Greeter)] &'a T` above).
1. A reference given with a lifetime of the provider or of a module (ex: `#[provide(&'a Config, self.config)]`) can be requested for as long as that lifetime, even beyond the provider borrow (ex: `fn config<'a>(provider: &Provider<'a>) -> &'a Config`). So it can't be requested through a bound for every provider borrow (ex: `for<'p> P: nject::Provider<'p, &'p Config>`), unless that lifetime is `'static`. Given with the borrow (`&'prov Config`, or `&Config`), it can't outlive the borrow, but can be requested through such bounds. The same goes, unless the module's generic arguments are `'static`, for an export borrowing the generic parameters of its module for the borrow (ex: `#[export(&'prov T, &self.0)]`), and for the field exports of a generic module.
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
### Use modules to export internal shared dependencies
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
        // Internal shared type exports must be made on fields (not the struct).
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
`#[cfg]` and `#[cfg_attr]` on fields apply to injection, imports, exports and provides: disabled fields don't need their types or dependencies to exist. To conditionally add a scope field, put `#[cfg_attr(condition, scope(...))]` on the provider.

The `allow` and `expect` lint attributes of a struct also apply to the code generated for it, which repeats its types and the expressions of its attributes.
#### Limitations
1. Internal dependencies can only be exported by a single module. To share a type between modules, make it visible to the provider (ex: `pub(crate)`) and export it on the struct as a [public dependency](#use-modules-to-export-public-dependencies).
1. Modules are imported through the name of their struct, or a `use` of it (including renames and re-exports), but not through a type alias: `#[module]` declares a macro with the struct's name, which the provider calls. Importing a type alias, or a struct without `#[module]`, fails with "cannot find macro `Name`".
1. A provider imports up to about 120 modules (scopes included): each import nests a macro call. Beyond that, compilation fails with "recursion limit reached". Raise the limit at the root of the crate declaring the provider (ex: `#![recursion_limit = "256"]`).

### Use modules to export public dependencies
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
    // Public type exports must be made on the struct (not the fields).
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
    // Modules can be imported through any path, including `use` aliases and re-exports.
    sub_mod: sub::Module,
}

fn main() {
    let provider: Provider = init!();
    let _facade = provider.provide::<sub::Facade>();
}
```
#### Limitations
1. Public exported types must be at least as visible as the module struct. For instance, a module exporting a `pub(crate)` type must be declared `pub(crate)` (or less visible).
1. When several sources give a type, the last one written wins: a provider uses its last `#[provide]` of the type, otherwise the last export of the type in the last module exporting it (in import order). Attributes on a struct are written before those on its fields. In a scope, the scope's modules come after its provider's, and the scope's fields and `#[provide]`s after its provider's `#[provide]`s, whatever the order of the attributes. Iteration returns every source of the type, in the same order: the exports of the imported modules, then the `#[provide]`s, so the last value is the provided one. Sources are matched by how their type is written: by name across structs, and by written type on the same struct (see the [limitations of exports](#use-modules-to-export-multiple-implementations-for-a-public-type)).
1. Sources can't be decorated: a source can't wrap another source of the same type (ex: to add logging to an exported `Box<dyn Greeter>`). When a source asks for the type it gives, it gets the selected source of the type, not the previous one. When it's the selected source itself, that's a cycle: rejected at compile time in its factory inputs (ex: `#[provide(u32, |inner: u32| inner + 10)]`), and a stack overflow at runtime in its body. Have the decorator ask for another type, such as the implementation it wraps (ex: `#[provide(Box<dyn Greeter>, |inner: GreeterOne| Box::new(Logged(inner)))]`), or give the decorated value its own type (ex: `#[provide(LoggedGreeter, |inner: Box<dyn Greeter>| LoggedGreeter(Logged(inner)))]`).
1. Cycles through the body of a `#[provide]` aren't detected: they compile, and overflow the stack at runtime. A body calls its own `#[provide]` when it iterates over its type (ex: `#[provide(u32, self.iter::<u32>().sum())]`), or provides it while being the selected source (ex: `#[provide(u32, self.provide::<u32>() + 1)]`), directly or through other types and functions (ex: `self.provide::<Doubled>()`, where `Doubled` is injected with the `u32`). Dependencies declared as factory inputs are checked instead: a cycle through them is rejected at compile time. To combine the values of a type, give the result another type (ex: `#[provide(Total, Total(self.iter::<u32>().sum()))]`).
1. A type exported on a module struct can't also be `#[injectable]`, and a type exported on a module field can't also be given by a `#[provide]`. Otherwise, compilation fails with conflicting implementations of `Provider`.

### Use generic modules
```rust
use nject::{init, injectable, provider};

mod sub {
    use nject::{injectable, module};

    #[injectable]
    struct Repeat(#[inject(3)] usize); // Not visible outside of module.

    #[injectable]
    #[module]
    // Generic parameters can be used in public exports.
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

fn main() {
    let provider: Provider = init!();
    assert_eq!(provider.provide::<Vec<i32>>(), vec![7, 7, 7]);
}
```
#### Limitations
1. An internal export can't be a generic parameter (`#[export] value: T`): its implementation would cover types of other crates, which Rust doesn't allow. Export it on the struct instead (ex: `#[export(&'prov T, &self.value)]`).
1. A generic provider importing a module with its own generic parameters (ex: `Provider<T>` importing `Module<T>`) can't get the exports that are a generic parameter or a reference to it (ex: `T` or `&'prov T`), nor two exports that are the same type for some generic args (ex: `Vec<T>` and `Vec<u8>`): their implementations of `Provider` overlap. Import the module with concrete generic args instead (ex: `Module<String>`), where exports of the same type are merged.

### Use modules to export multiple implementations for a public type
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
    // `Greeter` is private to the crate, so the module can't be `pub`.
    #[export(&'prov dyn Greeter, &self.greeter)]
    pub(crate) struct OneModule {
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
    // Exports of different modules with the same type name are merged, whatever their path
    // (ex: `crate::Greeter`).
    #[export(&'prov dyn Greeter, &self.greeter)]
    pub(crate) struct TwoModule {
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
1. Macros can't resolve types, so exports and `#[provide]`s are merged by how their type is written. Those written on different structs (each imported module, and the provider with its scopes) are merged by type name: paths are ignored (`&'prov dyn crate::Greeter` and `&'prov dyn Greeter` are merged). Those written on the same struct are merged by written type, unless another struct gives the same type name: a module can export both `db::Config` and `http::Config`, but the same type written with two paths (ex: `Config` and `crate::Config`) fails to compile with conflicting implementations. The generic args of an import and `Self` are written where the module is imported, so a module's exports using them are merged by name with its other exports (ex: `Vec<T>`, imported as `Module<crate::Config>`, and `Vec<Config>`). Merging never depends on the order of trait object bounds (`dyn Greeter + Send` and `dyn Send + Greeter`).
1. Exports and `#[provide]`s with the same name written on different structs must be the same type. Otherwise, compilation fails with "`http::Config` and `db::Config` are different types given with the same name". To give both, give one of them a distinct name with a type alias (ex: `pub type HttpConfig = http::Config;`) and export or provide it with that name.
1. A type alias is a different name: exports and `#[provide]`s of `Handler` and of an alias to it (ex: `type MyHandler = Handler;`) are not merged, and fail to compile with conflicting implementations.
1. An associated type is a different name too: an export of `T::Item` is not merged with exports of the type it resolves to (ex: `i32`). To merge them, make it a generic parameter of the module, given where the module is imported (ex: `Module<T: Source<Item = I>, I>` exporting `I`, imported as `Module<Tag, i32>`).
1. Exports and `#[provide]`s of a type must use the same lifetimes: `&'static Config` and `&'prov Config` are not merged, and fail to compile with conflicting implementations (`'prov` can be `'static`).

### Use all the values of a type as a factory input
A factory input written `All<T>` gets every value of `T`, like `provider.iter::<T>()`: an `nject::Iter` over the exports of the imported modules, then the `#[provide]`s, each created as it is reached. It works in the factories of `#[inject]`, `#[provide]`, `#[export]`, `#[lazy]` and scope fields.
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

fn main() {
    let provider: Provider = init!();
    assert_eq!(provider.provide::<Ports>().0, [80, 443]);
    assert_eq!(provider.provide::<usize>(), 2);
}
```
#### Limitations
1. A factory can't iterate over the type it gives (ex: `#[provide(u16, |ports: All<u16>| ports.sum())]`): its own value would be one of them, so it fails to compile. Give the result another type (ex: `Ports` above).
1. `All` is recognized by its name: import `nject::All`. To request a type of your own named `All`, qualify it (ex: `self::All<T>`).

### Initialize modules created from other modules
`init!()` creates a provider and the modules it imports from scratch. When creating a module requires the exports of another module, list the modules in `init!`, dependencies first. When a module keeps references to the exports of another module, use the block form, which keeps the modules listed before it alive, and list the module with an elided or named lifetime (ex: `PortModule<'_>` or `PortModule<'a>`). Only the first listed module can have a `'static` lifetime: nothing is listed before it.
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

A scope field is created by its provider (ex: `ScopeDep` above), or by its factory (ex: `#[scope(#[inject(|config: &Config| Session::new(config))] Session)]`), once per scope. A factory gets the scope fields before it that are shared references, as written (ex: `|request: &'scope Request|` gets the arg `&'scope Request`), and what the provider gives for its other inputs. An `#[arg]` is given to the scope method, so it can't have a factory.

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
1. A provider's `#[provide]` whose factory inputs are only given by a scope is only available in the scope. Its value must still compile for the provider: what it uses besides its factory inputs (ex: `self.provide()`) can't be only provided by a scope.
1. In a scope, `self` converts to the provider only where Rust applies deref (ex: method calls, arguments typed as the provider). Where a type is inferred from `self`, it is the scope's: name the provider with `Self` if the scope doesn't fit (ex: `Self::clone(self)` rather than `self.clone()`, which clones the reference to the scope; `describe::<Self>(self)` rather than `describe(self)` if only the provider implements what `describe` requires).
### Create values on first use with `#[lazy]` fields
A field of type `Lazy<T>` marked `#[lazy(factory)]` gives `&T`: the factory creates the value on the first request (or the first iteration reaching it), and the requests after get the same value. Without a factory (`#[lazy]`), the value is injected. `init!()` creates the field empty; when creating the struct by hand, use `Lazy::uninit()`, or `Lazy::initialized(value)` to give the value.

The field owns the value. On a provider, its scopes share it; on a module, it is exported, after the exports written on the struct; on a scope (ex: `#[scope(#[lazy(|| Session::new())] Lazy<Session>)]`), each scope creates its own. The factory gets its inputs from the provider owning the field, whatever requests the value first, and `self` is the struct holding the field. If the factory panics, the next request retries.
```rust
use nject::{Lazy, LazyLock, init, injectable, module, provider};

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
struct Provider {
    #[import]
    cache: CacheModule,
    #[lazy(|port: u16| Pool { port })]
    pool: Lazy<Pool>,
    // Shared between threads.
    #[lazy(|| vec![1, 2, 3])]
    numbers: LazyLock<Vec<u8>>,
}

fn main() {
    let provider: Provider = init!();
    assert!(provider.pool.get().is_none());
    let pool: &Pool = provider.provide();
    assert_eq!(pool.port, 5432);
    assert!(std::ptr::eq(pool, provider.provide::<&Pool>()));
    assert_eq!(provider.provide::<&String>(), "cache:5432");
    assert_eq!(provider.provide::<&Vec<u8>>(), &[1, 2, 3]);
}
```
`Lazy<T>` is single-threaded: a provider containing one isn't `Sync`. To share a provider between threads, use `LazyLock<T>`: the first thread requesting the value creates it while the others wait. It needs the `std` feature, on by default.
#### Limitations
1. A module whose lazy factories take inputs (or with a bare `#[lazy]`) must be imported by value: a module imported by reference may be shared by providers giving different dependencies. Imported by reference, its lazy values fail to compile where they are requested. A factory without inputs (ex: `#[lazy(|| Pool::new(&self.config))]`) can be borrowed.
1. A struct with `#[lazy]` fields can't be both a module and a provider: its values would be created by the providers importing it, and by itself.
1. Cycles between lazy values through their factory inputs are rejected at compile time. Through the body of a factory (ex: `self.provide()`), they aren't detected: a `LazyLock` requested by its own factory panics, and a `Lazy` panics if the nested request creates the value, else overflows the stack.
1. The type of a `#[lazy]` field is recognized by its name, `Lazy` or `LazyLock`: a type alias of one of them isn't.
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
