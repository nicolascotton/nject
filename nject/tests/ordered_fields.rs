//! The fields of a provider, a module or a scope get what the struct gives with its own attributes,
//! those after its sources the sources of the fields before them, else what the provider creating
//! it gives.

use nject::{init, inject, injectable, module, provider};
use std::sync::Arc;

#[test]
fn wide_tuple_from_an_earlier_field_has_no_fixed_stack_limit() {
    macro_rules! check {
        ($($t:ty),*) => {{
            type Wide = ($($t,)* u32);
            #[injectable]
            #[provider]
            struct App(#[provide(Wide, |x| ($(<$t>::default(),)* *x))] #[inject(42)] u32, Wide);
            let app: App = init!();
            assert_eq!(app.1.128, 42);
        }};
    }
    macro_rules! double {
        ([]; $($t:ty),*) => { check!($($t),*) };
        ([$n:tt $($rest:tt)*]; $($t:ty),*) => { double!([$($rest)*]; $($t,)* $($t),*) };
    }
    double!([7 6 5 4 3 2 1]; u8);
}

struct ConnStr(&'static str);

#[injectable]
struct Db(#[inject(|conn: &ConnStr| conn.0)] &'static str);

#[test]
fn field_after_a_provide_field_should_get_its_value() {
    // Given
    #[injectable]
    #[provider]
    struct App {
        #[provide]
        #[inject(ConnStr("postgres://app"))]
        conn: ConnStr,
        #[provide]
        db: Db,
    }
    // When
    let app: App = init!();
    // Then
    assert_eq!(app.provide::<&Db>().0, "postgres://app");
}

#[test]
fn module_imported_after_another_should_be_created_from_its_exports() {
    // Given
    #[injectable]
    struct Config(#[inject(5432)] u16);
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
        #[inject(|config: &Config| Pool { port: config.0 })]
        #[export]
        pool: Pool,
    }
    #[injectable]
    #[provider]
    struct Provider(#[import] ConfigModule, #[import] PoolModule);
    // When
    let provider: Provider = init!();
    // Then
    assert_eq!(provider.provide::<&Pool>().port, 5432);
}

#[test]
fn module_field_after_an_export_field_should_get_its_value() {
    // Given
    #[injectable]
    #[module]
    struct DbModule {
        #[export]
        #[inject(ConnStr("postgres://module"))]
        conn: ConnStr,
        #[export]
        db: Db,
    }
    #[injectable]
    #[provider]
    struct Provider(#[import] DbModule);
    // When
    let provider: Provider = init!();
    // Then
    assert_eq!(provider.provide::<&Db>().0, "postgres://module");
}

#[test]
fn sources_of_the_fields_before_should_win_over_the_provider_creating_the_struct() {
    // Given
    #[inject(|conn: &ConnStr, port: u16| Self(format!("{}:{port}", conn.0)))]
    struct Endpoint(String);
    #[provider]
    #[provide(&'prov ConnStr, &self.0)]
    #[provide(u16, 5432)]
    struct Outer(ConnStr);
    #[injectable]
    #[provider]
    struct App {
        // Before the sources: from the provider creating the struct.
        before: Endpoint,
        #[provide]
        #[inject(ConnStr("inner"))]
        conn: ConnStr,
        // After: from the field above, and from the provider creating the struct.
        after: Endpoint,
    }
    let outer = Outer(ConnStr("outer"));
    // When
    let app: App = outer.provide();
    // Then
    assert_eq!(
        (app.before.0, app.after.0),
        ("outer:5432".into(), "inner:5432".into())
    );
}

#[test]
fn fields_using_a_lifetime_of_the_struct_should_get_the_fields_before_them_then_the_provider_creating_it()
 {
    // Given
    struct Dep(u8);
    #[injectable]
    struct Facade<'a>(&'a Dep);
    #[provider]
    #[provide(&'prov ConnStr, &ConnStr("outer"))]
    struct Outer(#[provide] Dep);
    #[injectable]
    #[provider]
    struct App<'a> {
        #[provide]
        #[inject(ConnStr("inner"))]
        conn: ConnStr,
        // Its input using the struct's lifetime from `Outer`, the other from the field before.
        #[inject(|conn: &ConnStr, dep: &'a Dep| (conn.0, dep.0))]
        inputs: (&'static str, u8),
        // A field can't borrow the fields before it: from `Outer`.
        borrowed: &'a ConnStr,
        // A type with lifetimes that no source gives: created by `Outer`.
        facade: Facade<'a>,
        db: Db,
        #[provide]
        #[inject(|dep: &'a Dep| dep)]
        dep: &'a Dep,
        // Given by the field before, as written.
        same: &'a Dep,
    }
    let outer = Outer(Dep(7));
    // When
    let app: App = outer.provide();
    // Then
    assert_eq!(app.inputs, ("inner", 7));
    assert_eq!(
        (app.borrowed.0, app.facade.0.0, app.db.0),
        ("outer", 7, "inner")
    );
    assert!(core::ptr::eq(app.same, app.dep));
}

#[test]
fn generic_struct_created_by_a_provider_borrowing_locals_should_create_its_fields_in_order() {
    // Given
    struct Wrapper<T>(T);
    struct Dep(u8);
    #[module]
    #[export(&'prov Dep, self.0)]
    struct DepModule<'a>(&'a Dep);
    #[provider]
    struct Outer<'a, T>(#[import] DepModule<'a>, #[provide] Wrapper<T>);
    #[injectable]
    #[provider]
    struct App<T: Copy + AsRef<[u8]>> {
        #[provide]
        #[inject(|dep: &Dep| dep.0)]
        byte: u8,
        // Inputs using `T`, and the field before.
        #[inject(|byte: &u8, data: &Wrapper<T>| byte + data.0.as_ref()[0])]
        sum: u8,
        #[inject(|data: &Wrapper<T>| data.0)]
        data: T,
    }
    let (dep, bytes) = (Dep(5), [2u8]); // Locals: `T` is `&[u8]` borrowing one.
    let outer = Outer(DepModule(&dep), Wrapper(&bytes[..]));
    // When
    let app: App<&[u8]> = outer.provide();
    // Then
    assert_eq!((app.sum, app.data), (7, &[2u8][..]));
}

#[test]
fn init_with_listed_modules_should_create_fields_in_order() {
    // Given
    #[injectable]
    #[module]
    #[export(u16, self.0)]
    struct PortModule(#[inject(5432)] u16);
    struct Endpoint(String);
    #[injectable]
    #[provider]
    struct App {
        #[provide]
        #[inject(ConnStr("listed"))]
        conn: ConnStr,
        #[inject(|conn: &ConnStr, port: u16| Endpoint(format!("{}:{port}", conn.0)))]
        endpoint: Endpoint,
    }
    // When
    let app: App = init!(PortModule);
    // Then
    assert_eq!(app.endpoint.0, "listed:5432");
}

#[test]
fn nested_provider_should_create_its_fields_in_order_from_the_fields_before_it() {
    // Given
    struct Endpoint(String);
    #[injectable]
    #[provider]
    struct Inner {
        #[provide]
        #[inject(5432u16)]
        port: u16,
        #[inject(|conn: &ConnStr, port: &u16| Endpoint(format!("{}:{port}", conn.0)))]
        endpoint: Endpoint,
    }
    #[injectable]
    #[provider]
    struct App {
        #[provide]
        #[inject(ConnStr("nested"))]
        conn: ConnStr,
        inner: Inner,
    }
    // When
    let app: App = init!();
    // Then
    assert_eq!(app.inner.endpoint.0, "nested:5432");
}

#[test]
fn scope_field_should_get_the_scope_fields_before_it() {
    // Given
    struct RequestId(u32);
    #[injectable]
    struct Handler(#[inject(|id: &RequestId, port: u16| format!("{}:{port}", id.0))] String);
    #[injectable]
    #[module]
    #[export(u16, 8080)]
    struct PortModule;
    #[injectable]
    #[provider]
    #[scope(#[arg] RequestId)]
    #[scope(#[import] PortModule)]
    #[scope(Handler)]
    struct Root;
    let root: Root = init!();
    // When
    let scope = root.scope(RequestId(7));
    // Then
    assert_eq!(scope.provide::<&Handler>().0, "7:8080");
}

#[test]
fn fields_between_many_sources_should_get_the_sources_before_them() {
    // Given
    #[injectable]
    struct Seen(u8);
    #[injectable]
    #[module]
    #[export(u8, 10)]
    struct TenModule;
    #[provider]
    #[provide(u8, 0)]
    struct Outer;
    // Enough sources for a tree of three levels, with fields between them.
    #[injectable]
    #[provider]
    struct App {
        first: Seen,
        #[provide(u8, |v| *v)]
        #[inject(1)]
        a: u8,
        after_a: Seen,
        #[provide(u8, |v| *v)]
        #[inject(2)]
        b: u8,
        #[provide(u8, |v| *v)]
        #[inject(3)]
        c: u8,
        after_c: Seen,
        #[import]
        ten: TenModule,
        // A module before the values: they win.
        after_ten: Seen,
        #[provide(u8, |v| *v)]
        #[inject(4)]
        d: u8,
        #[provide(u8, |v| *v)]
        #[inject(5)]
        e: u8,
        #[provide(u8, |v| *v)]
        #[inject(6)]
        f: u8,
        #[provide(u8, |v| *v)]
        #[inject(7)]
        g: u8,
        last: Seen,
    }
    // When
    let app: App = Outer.provide();
    // Then
    let seen = [
        &app.first,
        &app.after_a,
        &app.after_c,
        &app.after_ten,
        &app.last,
    ];
    assert_eq!(seen.map(|s| s.0), [0, 1, 3, 3, 7]);
}

#[test]
fn reference_field_with_a_lifetime_of_the_struct_should_be_given_to_the_fields_after_it() {
    // Given
    struct Config(u8);
    #[injectable]
    struct Port(#[inject(|config: &Config| config.0)] u8);
    #[provider]
    #[provide(&'prov Config, &self.0)]
    struct Outer(Config);
    #[injectable]
    #[provider]
    struct App<'a> {
        #[provide]
        config: &'a Config,
        port: Port,
    }
    let outer = Outer(Config(4));
    // When
    let app: App = outer.provide();
    // Then
    assert_eq!(app.port.0, 4);
}

#[test]
fn field_factory_using_the_struct_should_not_be_given_to_the_fields_after_it() {
    // Given
    struct Name(&'static str);
    #[injectable]
    struct Greeting(#[inject(|greeting: String| greeting)] String);
    #[provider]
    #[provide(String, "outer".to_owned())]
    struct Outer;
    #[injectable]
    #[provider]
    struct App {
        #[inject("!")]
        suffix: &'static str,
        // Uses the struct, only complete once all its fields are created.
        #[provide(String, |name| format!("{}{}", name.0, self.suffix))]
        #[inject(Name("hi"))]
        name: Name,
        greeting: Greeting,
    }
    // When
    let app: App = Outer.provide();
    // Then
    assert_eq!(app.greeting.0, "outer");
    assert_eq!(app.provide::<String>(), "hi!");
}

#[test]
fn field_factory_using_the_struct_type_should_be_given_to_the_fields_after_it() {
    // Given
    struct Name(&'static str);
    #[injectable]
    struct Greeting(#[inject(|greeting: Option<String>| greeting.unwrap())] String);
    #[provider]
    struct Outer;
    #[injectable]
    #[provider]
    struct App {
        // `Self` is the struct's type: it doesn't need the struct.
        #[provide(Option<String>, |name| Self::greet(name))]
        #[inject(Name("hi"))]
        name: Name,
        greeting: Greeting,
    }
    impl App {
        fn greet(name: &Name) -> Option<String> {
            Some(format!("{} there", name.0))
        }
    }
    // When
    let app: App = Outer.provide();
    // Then
    assert_eq!(app.greeting.0, "hi there");
    assert_eq!(app.provide::<Option<String>>().as_deref(), Some("hi there"));
}

#[test]
fn imported_field_should_give_its_exports_and_its_provides_to_the_fields_after_it() {
    // Given
    #[injectable]
    #[module]
    #[export(u16, 7)]
    struct PortModule;
    #[injectable]
    struct Uses(#[inject(|_module: &PortModule, port: u16| port)] u16);
    #[provider]
    struct Outer;
    #[injectable]
    #[provider]
    struct App {
        #[import]
        #[provide]
        ports: PortModule,
        uses: Uses,
    }
    // When
    let app: App = Outer.provide();
    // Then
    assert_eq!(app.uses.0, 7);
}

#[test]
fn struct_created_by_a_scope_should_inject_the_scope_into_the_fields_after_its_sources() {
    // Given
    struct RequestId(u8);
    struct Conn(u8);
    #[injectable]
    struct UsesScope(#[inject(|scope: &RootScope| scope.0.0)] u8);
    #[injectable]
    #[provider]
    struct App {
        #[provide]
        #[inject(Conn(1))]
        conn: Conn,
        uses: UsesScope,
    }
    #[injectable]
    #[provider]
    #[scope(#[arg] RequestId)]
    struct Root;
    let root: Root = init!();
    let scope = root.scope(RequestId(9));
    // When
    let app: App = scope.provide();
    // Then
    assert_eq!((app.uses.0, app.conn.0), (9, 1));
}

#[test]
fn scope_field_should_get_the_scope_fields_before_it_then_its_provider() {
    // Given
    #[injectable]
    #[module]
    #[export(u16, 2)]
    struct ScopeModule;
    #[injectable]
    struct Seen(#[inject(|port: u16| port)] u16);
    #[injectable]
    #[provider]
    #[provide(u16, 1)]
    #[scope(#[import] ScopeModule)]
    #[scope(Seen)]
    struct Root;
    let root: Root = init!();
    // When
    let scope = root.scope();
    // Then
    // The scope's import is before `Seen`: it wins over the provider. The scope itself gives the
    // provider's `#[provide]`, which wins over the modules.
    assert_eq!((scope.provide::<&Seen>().0, scope.provide::<u16>()), (2, 1));
}

#[test]
fn field_should_decorate_the_source_of_its_type_given_by_a_field_before_it() {
    // Given
    trait Greeter: Send + Sync {
        fn greet(&self) -> String;
    }
    struct Hello;
    impl Greeter for Hello {
        fn greet(&self) -> String {
            "hello".into()
        }
    }
    struct Logged(Arc<dyn Greeter>);
    impl Greeter for Logged {
        fn greet(&self) -> String {
            format!("[log] {}", self.0.greet())
        }
    }
    #[injectable]
    #[module]
    #[export(Arc<dyn Greeter>, Arc::new(Hello))]
    struct GreeterModule;
    #[injectable]
    #[provider]
    struct App {
        #[import]
        greeters: GreeterModule,
        // Gets the module's greeter: the last source, it gives the decorated one.
        #[provide(Arc<dyn Greeter>, |logged| logged.clone())]
        #[inject(|inner: Arc<dyn Greeter>| Arc::new(Logged(inner)) as Arc<dyn Greeter>)]
        logged: Arc<dyn Greeter>,
        #[provide(u32, |value| *value)]
        #[inject(32)]
        base: u32,
        #[provide(u32, |value| *value)]
        #[inject(|inner: u32| inner + 10)]
        decorated: u32,
    }
    // When
    let app: App = init!();
    // Then
    assert_eq!(app.provide::<Arc<dyn Greeter>>().greet(), "[log] hello");
    assert_eq!(app.iter::<u32>().collect::<Vec<_>>(), [32, 42]);
}

#[test]
fn field_should_get_a_dyn_trait_with_an_auto_trait_given_by_a_field_before_it() {
    // Given
    trait Greeter {
        fn greet(&self) -> &'static str;
    }
    struct Hello;
    impl Greeter for Hello {
        fn greet(&self) -> &'static str {
            "hello"
        }
    }
    struct Greeting(&'static str);
    #[injectable]
    #[provider]
    struct App {
        #[provide(dyn Greeter + Send)]
        #[inject(Hello)]
        hello: Hello,
        #[provide]
        #[inject(|greeter: &(dyn Greeter + Send)| Greeting(greeter.greet()))]
        greeting: Greeting,
    }
    // When
    let app: App = init!();
    // Then
    assert_eq!(app.provide::<&Greeting>().0, "hello");
}

#[test]
fn fields_after_the_sources_should_get_the_long_references_of_the_provider_creating_the_struct() {
    // Given
    struct Config(u8);
    #[inject(|last: &Config| Self(last.0))]
    struct Seen(u8);
    #[module]
    #[export(&'a Config, self.0)]
    struct ConfigModule<'a>(&'a Config);
    // References with its own lifetime: they can outlive its borrow.
    #[provider]
    #[provide(&'a Config, self.second)]
    struct Outer<'a> {
        #[import]
        module: ConfigModule<'a>,
        #[provide]
        first: &'a Config,
        second: &'a Config,
    }
    #[injectable]
    #[provider]
    struct App {
        #[provide]
        #[inject(1u16)]
        tag: u16,
        seen: Seen,
    }
    let (zero, one, two) = (Config(0), Config(1), Config(2));
    let outer = Outer {
        module: ConfigModule(&zero),
        first: &one,
        second: &two,
    };
    fn outlives_the_borrow<'a>(outer: &Outer<'a>) -> &'a Config {
        outer.provide()
    }
    // When
    let app: App = outer.provide();
    // Then
    assert_eq!(app.seen.0, 1);
    assert_eq!(outlives_the_borrow(&outer).0, 1);
}

#[test]
fn field_should_get_the_long_references_exported_by_a_module_imported_before_it() {
    // Given
    struct Dep(u8);
    #[inject(|dep: &Dep| Self(dep.0))]
    struct Seen(u8);
    #[injectable]
    #[module]
    #[export(&'a Dep, self.0)]
    struct DepModule<'a>(&'a Dep);
    #[provider]
    #[provide(&'prov Dep, &self.0)]
    struct Outer(Dep);
    #[injectable]
    #[provider]
    struct App<'a> {
        #[import]
        deps: DepModule<'a>,
        seen: Seen,
    }
    let outer = Outer(Dep(5));
    // When
    let app: App = outer.provide();
    // Then
    assert_eq!(app.seen.0, 5);
}

#[test]
fn field_after_a_source_should_get_the_long_references_of_a_module_listed_in_init() {
    // Given
    struct Config(u8);
    #[injectable]
    #[module]
    struct Holder(
        #[export]
        #[inject(Config(9))]
        Config,
    );
    #[injectable]
    #[module]
    #[export(&'a Config, self.0)]
    struct ConfigModule<'a>(&'a Config);
    #[injectable]
    struct Uses(#[inject(|config: &Config| config.0)] u8);
    #[injectable]
    #[provider]
    struct App {
        #[provide]
        #[inject(1u16)]
        tag: u16,
        uses: Uses,
    }
    // When
    init! {
        let app: App = Holder, ConfigModule<'_>;
    }
    // Then
    assert_eq!(app.uses.0, 9);
}

#[test]
fn scope_field_should_get_the_long_references_of_its_provider() {
    // Given
    struct Config(u8);
    struct RequestId(u8);
    #[injectable]
    struct Handler(#[inject(|id: &RequestId, config: &Config| id.0 + config.0)] u8);
    #[provider]
    #[scope(#[arg] RequestId)]
    #[scope(Handler)]
    struct Root<'a> {
        #[provide]
        config: &'a Config,
    }
    let config = Config(4);
    let root = Root { config: &config };
    // When
    let scope = root.scope(RequestId(3));
    // Then
    assert_eq!(scope.provide::<&Handler>().0, 7);
}

#[test]
fn generic_field_after_a_source_should_get_a_reference_with_a_lifetime_of_the_provider_creating_it()
{
    // Given
    struct Base(u8);
    #[provider]
    struct Outer<'b> {
        #[provide]
        base: &'b Base,
    }
    #[injectable]
    #[provider]
    struct App<T> {
        #[provide]
        #[inject(1u16)]
        tag: u16,
        value: T,
    }
    let base = Base(5);
    let outer = Outer { base: &base };
    // When
    let app: App<&Base> = outer.provide();
    // Then
    assert_eq!(app.value.0, 5);
}

#[test]
fn generic_field_after_a_source_should_get_a_static_reference_from_a_static_provider() {
    // Given
    struct Base(u8);
    static BASE: Base = Base(9);
    #[provider]
    struct Outer<'b> {
        #[provide]
        base: &'b Base,
    }
    #[injectable]
    #[provider]
    struct App<T> {
        #[provide]
        #[inject(1u16)]
        tag: u16,
        value: T,
    }
    let outer: Outer<'static> = Outer { base: &BASE };
    // When
    let app: App<&'static Base> = outer.provide();
    // Then
    assert_eq!(app.value.0, 9);
}

#[test]
fn generic_field_should_get_a_reference_with_a_lifetime_of_the_struct_from_a_field_before_it() {
    // Given
    struct Base(u8);
    #[provider]
    #[provide(&'prov Base, &self.0)]
    struct Outer(Base);
    #[injectable]
    #[provider]
    struct App<'b, T> {
        #[provide]
        #[inject(|_: &Base| &Base(6))]
        base: &'b Base,
        value: T,
    }
    let outer = Outer(Base(1));
    // When
    let app: App<&Base> = outer.provide();
    // Then
    assert_eq!(app.value.0, 6);
}

#[test]
fn generic_field_should_get_a_reference_exported_by_a_module_imported_before_it() {
    // Given
    struct Base(u8);
    static BASE: Base = Base(7);
    #[module]
    #[export(&'b Base, self.0)]
    struct BaseModule<'b>(&'b Base);
    #[provider]
    #[provide(&'prov Base, &self.0)]
    struct Outer(Base);
    #[injectable]
    #[provider]
    struct App<'b, T> {
        #[import]
        #[inject(BaseModule(&BASE))]
        module: BaseModule<'b>,
        value: T,
    }
    let outer = Outer(Base(1));
    // When
    let app: App<&Base> = outer.provide();
    // Then
    assert_eq!(app.value.0, 7);
}

#[test]
fn field_after_a_source_with_lifetimes_that_no_source_gives_should_be_created_by_the_provider_creating_the_struct()
 {
    // Given
    struct Base(u8);
    #[injectable]
    struct Uses<'b>(&'b Base);
    #[provider]
    struct Outer<'b> {
        #[provide]
        base: &'b Base,
    }
    #[injectable]
    #[provider]
    struct Inner<T> {
        #[provide]
        #[inject(2u32)]
        count: u32,
        value: T,
    }
    #[injectable]
    #[provider]
    struct App<'b, T, U> {
        #[provide]
        #[inject(|_: &Base| &Base(3))]
        base: &'b Base,
        // Their types borrow for lifetimes of `Outer`: it creates them.
        uses: T,
        inner: Inner<U>,
    }
    let base = Base(8);
    let outer = Outer { base: &base };
    // When
    let app: App<Uses, &Base> = outer.provide();
    // Then
    assert_eq!((app.uses.0.0, app.inner.value.0), (8, 8));
}

#[test]
fn factory_input_after_a_source_not_naming_the_borrow_should_be_given_as_written() {
    // Given
    struct Base(u8);
    static BASE: Base = Base(9);
    #[injectable]
    struct Uses<'b>(&'b Base);
    #[provider]
    struct Outer<'b> {
        #[provide]
        base: &'b Base,
    }
    #[injectable]
    #[provider]
    struct App<T: Copy, U> {
        #[provide]
        #[inject(1u16)]
        tag: u16,
        #[inject(|value: T| value)]
        value: T,
        #[inject(|base: &'static Base| base.0)]
        byte: u8,
        // Injected by `Outer`: its type borrows for a lifetime of `Outer`.
        #[inject(|uses: U| uses)]
        uses: U,
    }
    let outer: Outer<'static> = Outer { base: &BASE };
    // When
    let app: App<&Base, Uses> = outer.provide();
    // Then
    assert_eq!((app.value.0, app.byte, app.uses.0.0), (9, 9, 9));
}

#[test]
fn dependencies_of_fields_after_a_source_should_get_a_long_reference_as_written() {
    // Given
    struct Config(u16);
    static CONFIG: Config = Config(5432);
    struct Holder<T>(T);
    static HOLDER: Holder<u16> = Holder(7);
    #[injectable]
    struct FromInput(#[inject(|config: &'static Config| config.0)] u16);
    #[injectable]
    struct FromField(&'static Config);
    #[nject::inject(|config: &'static Config| Self(config.0))]
    struct FromStruct(u16);
    #[injectable]
    struct FromGeneric<T: Copy + 'static>(#[inject(|holder: &'static Holder<T>| holder.0)] T);
    #[injectable]
    #[module]
    #[export(u32, |config: &'static Config| u32::from(config.0) + 1)]
    struct ExportModule;
    #[injectable]
    struct FromExport(#[inject(|value: u32| value)] u32);
    #[injectable]
    #[provider]
    struct App<'a> {
        // Long references with a lifetime of the struct, here `'static`.
        #[provide]
        #[inject(&CONFIG)]
        config: &'a Config,
        #[provide]
        #[inject(&HOLDER)]
        holder: &'a Holder<u16>,
        #[import]
        module: ExportModule,
        from_input: FromInput,
        from_field: FromField,
        from_struct: FromStruct,
        from_generic: FromGeneric<u16>,
        from_export: FromExport,
    }
    // When
    let app: App<'static> = init!();
    // Then
    assert_eq!(
        (app.from_input.0, app.from_field.0.0, app.from_struct.0),
        (5432, 5432, 5432)
    );
    assert_eq!((app.from_generic.0, app.from_export.0), (7, 5433));
}

#[test]
fn generic_field_after_a_source_should_get_a_module_listed_in_init() {
    // Given
    #[injectable]
    #[module]
    struct BaseModule(#[inject(4u8)] u8);
    #[injectable]
    #[provider]
    struct App<T> {
        #[provide]
        #[inject(1u16)]
        tag: u16,
        value: T,
    }
    // When
    init! {
        let app: App<&BaseModule> = BaseModule;
    }
    // Then
    assert_eq!(app.value.0, 4);
}

#[test]
fn fields_should_get_the_values_given_by_attributes_on_the_struct_not_using_it() {
    // Given
    struct Base(u8);
    #[injectable]
    struct Tagged(#[inject(|tag: u16, label: String| format!("{label}{tag}"))] String);
    #[provider]
    #[provide(u8, 1)]
    #[provide(u16, 0)]
    #[provide(String, "outer".to_owned())]
    #[provide(&'prov Base, &self.0)]
    struct Outer(Base);
    #[injectable]
    #[module]
    // From the provider creating the module: the fields of `App` before it.
    #[export(u16, |count: &u32| *count as u16 + 38)]
    struct TagModule {
        #[export]
        #[inject(7u8)]
        code: u8,
        #[export]
        tagged: Tagged,
    }
    #[injectable]
    #[provider]
    // From the provider creating the struct, and the fields before.
    #[provide(String, |base: &Base, tag: &u32| format!("base{}-{tag}-", base.0))]
    // Uses the struct: only given once it is complete.
    #[provide(u16, self.offset as u16)]
    #[provide(u8, 10)]
    struct App {
        // Before the sources: gets the attributes on the struct too.
        #[inject(|value: u8| value + 1)]
        first: u8,
        #[provide]
        #[inject(2u32)]
        count: u32,
        #[inject(|value: u8| value + 1)]
        offset: u8,
        tagged: Tagged,
        #[import]
        module: TagModule,
    }
    let outer = Outer(Base(3));
    // When
    let app: App = outer.provide();
    // Then
    assert_eq!((app.first, app.offset), (11, 11));
    assert_eq!(app.tagged.0, "base3-2-0");
    assert_eq!(
        (app.module.code, app.module.tagged.0.as_str()),
        (7, "base3-2-40")
    );
    assert_eq!(app.provide::<u16>(), 11);
}

#[test]
fn fields_of_a_struct_without_sources_should_get_the_values_given_by_attributes_on_the_struct() {
    // Given
    struct Pool(u16);
    #[provider]
    #[provide(u16, 1)]
    struct Outer;
    #[injectable]
    #[module]
    #[export(u16, 5432)]
    struct PoolModule {
        // Its first source: gets the attributes on the struct.
        #[export]
        #[inject(|port: u16| Pool(port))]
        pool: Pool,
    }
    #[injectable]
    #[provider]
    #[provide(u16, 8080)]
    struct App {
        #[inject(|port: u16| format!(":{port}"))]
        address: String,
    }
    // When
    let module: PoolModule = Outer.provide();
    let app: App = Outer.provide();
    let initialized: App = init!();
    // Then
    assert_eq!(module.pool.0, 5432);
    assert_eq!(
        (app.address.as_str(), initialized.address.as_str()),
        (":8080", ":8080")
    );
}

#[test]
fn values_given_by_attributes_on_the_struct_should_name_any_type() {
    // Given
    struct Conn;
    // Named like a generic param of the temporary provider.
    struct NjectOuter;
    impl NjectOuter {
        fn value() -> u8 {
            6
        }
    }
    #[injectable]
    struct User(#[inject(|value: u8| value)] u8);
    #[provider]
    struct Outer;
    #[injectable]
    #[provider]
    #[provide(u8, NjectOuter::value())]
    struct App {
        #[provide]
        #[inject(Conn)]
        conn: Conn,
        user: User,
    }
    // When
    let app: App = Outer.provide();
    // Then
    assert_eq!(app.user.0, 6);
}

/// A value given with a path in the module, in the test below.
fn ten() -> u8 {
    10
}

#[test]
#[allow(unused_qualifications)]
fn values_given_by_attributes_on_the_struct_with_a_path_in_the_module_should_be_given() {
    // Given
    struct Conn;
    #[injectable]
    struct User(#[inject(|value: u8| value)] u8);
    #[provider]
    #[provide(u8, 1)]
    struct Outer;
    #[injectable]
    #[provider]
    // `self::` names the module, not the struct.
    #[provide(u8, self::ten())]
    struct App {
        #[provide]
        #[inject(Conn)]
        conn: Conn,
        user: User,
    }
    // When
    let app: App = Outer.provide();
    // Then
    assert_eq!(app.user.0, 10);
}

#[test]
fn values_given_by_attributes_on_the_struct_using_its_type_should_be_given_to_its_fields() {
    // Given
    #[injectable]
    struct Uses(u8);
    #[injectable]
    struct Label(String);
    #[injectable]
    struct Counter(u16);
    #[injectable]
    struct Values<T: 'static>(Vec<T>);
    #[provider]
    struct Outer;
    // `Self` is the struct's type: it doesn't need the struct.
    #[injectable]
    #[provider]
    #[provide(u8, Self::BASE + 1)]
    #[provide(String, |value: u8| format!("{}:{value}", Self::NAME))]
    struct App {
        uses: Uses,
        label: Label,
    }
    impl App {
        const BASE: u8 = 41;
        const NAME: &'static str = "app";
    }
    #[injectable]
    #[provider]
    #[provide(Vec<T>, vec![T::default(); Self::LEN])]
    struct Generic<'a, T: Default + Clone + 'static> {
        values: Values<T>,
        #[inject(core::marker::PhantomData)]
        marker: core::marker::PhantomData<&'a ()>,
    }
    impl<T: Default + Clone + 'static> Generic<'_, T> {
        const LEN: usize = 2;
    }
    #[injectable]
    #[module]
    #[export(u16, Self::start())]
    struct Module {
        counter: Counter,
    }
    impl Module {
        fn start() -> u16 {
            7
        }
    }
    // When
    let app: App = Outer.provide();
    let generic: Generic<u8> = Outer.provide();
    let module: Module = Outer.provide();
    // Then
    assert_eq!((app.uses.0, app.label.0.as_str()), (42, "app:42"));
    assert_eq!(generic.values.0, [0, 0]);
    assert_eq!(module.counter.0, 7);
}

#[test]
fn scope_field_with_a_lifetime_of_the_scope_after_another_should_be_created_by_its_provider() {
    // Given
    struct Base(u8);
    #[injectable]
    struct Counter(#[inject(3)] u8);
    // Its type has lifetimes that no source gives: created by `Root`, which outlives the scope.
    #[injectable]
    struct ScopedDep<'a>(&'a Base, #[inject(|counter: &Counter| counter.0)] u8);
    #[provider]
    #[scope(#[provide] Counter)]
    #[scope(ScopedDep<'scope>)]
    struct Root(#[provide] Base, #[provide] Counter);
    let root = Root(Base(5), Counter(9));
    // When
    let scope = root.scope();
    // Then
    let dep = scope.provide::<&ScopedDep>();
    assert_eq!((dep.0.0, dep.1, scope.provide::<&Counter>().0), (5, 9, 3));
}

#[test]
fn generic_field_should_get_the_provider_creating_the_struct_rather_than_a_borrow_of_a_field_before()
 {
    // Given
    struct Base(u8);
    #[injectable]
    #[module]
    struct BaseModule(
        #[export]
        #[inject(Base(2))]
        Base,
    );
    #[provider]
    #[provide(&'prov Base, &self.0)]
    struct Outer(Base);
    #[injectable]
    #[provider]
    struct App<T, U> {
        // Lend their `Base` for the borrow of the temporary provider only.
        #[provide]
        #[inject(Base(1))]
        base: Base,
        from_value: T,
        #[import]
        module: BaseModule,
        from_module: U,
    }
    let outer = Outer(Base(5));
    // When
    let app: App<&Base, &Base> = outer.provide();
    // Then
    assert_eq!((app.from_value.0, app.from_module.0), (5, 5));
}
