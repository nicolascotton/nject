//! A factory input asking for the type its source gives gets the previous source of that type: the
//! sources written before it, for a `#[provide]`, or the exports written before it in its module,
//! then the modules imported before its module, for an `#[export]`. A source can then wrap the one
//! it replaces.

use nject::{init, injectable, module, provider};

trait Greeter {
    fn greet(&self) -> String;
}

struct Hello;

impl Greeter for Hello {
    fn greet(&self) -> String {
        "hello".into()
    }
}

struct Logged(Box<dyn Greeter>);

impl Greeter for Logged {
    fn greet(&self) -> String {
        format!("[log] {}", self.0.greet())
    }
}

#[injectable]
#[module]
#[export(Box<dyn Greeter>, Box::new(Hello))]
struct GreeterModule;

#[injectable]
#[module]
#[export(u8, 1)]
struct OneModule;

#[injectable]
#[module]
#[export(u8, |x: u8| x * 10)]
struct TimesTenModule;

#[injectable]
struct Uses(u8);

// Each export wraps the one written before it.
#[injectable]
#[module]
#[export(u8, |x: u8| x + 1)]
#[export(String, |x: u8| x.to_string())]
#[export(u8, |x: u8| x * 10)]
#[export(String, |s: String| format!("<{s}>"))]
struct WrappingModule;

#[test]
fn provide_should_wrap_the_export_of_its_type_of_a_module() {
    // Given
    #[injectable]
    #[provider]
    #[provide(Box<dyn Greeter>, |inner: Box<dyn Greeter>| Box::new(Logged(inner)))]
    struct Provider(#[import] GreeterModule);
    let provider: Provider = init!();
    // When
    let greeter = provider.provide::<Box<dyn Greeter>>();
    // Then
    assert_eq!(greeter.greet(), "[log] hello");
}

#[test]
fn provides_should_wrap_the_provides_of_their_type_written_before_them() {
    // Given
    #[provider]
    #[provide(u32, 1)]
    #[provide(u32, |x: u32| x + 10)]
    #[provide(u32, |x: u32| x * 2)]
    struct Provider;
    // When
    let (value, values) = (
        Provider.provide::<u32>(),
        Provider.iter::<u32>().collect::<Vec<_>>(),
    );
    // Then
    assert_eq!((value, values), (22, vec![1, 11, 22]));
}

#[test]
fn provide_asking_for_its_type_through_an_alias_should_get_the_source_before_it() {
    // Given
    type Base = u8;
    #[provider]
    #[provide(u8, |base: Base| base + 1)]
    struct Provider(#[import] OneModule);
    // When
    let value = Provider(OneModule).provide::<u8>();
    // Then
    assert_eq!(value, 2);
}

#[test]
fn provide_asking_for_its_type_without_a_source_before_it_should_inject_it() {
    // Given
    #[injectable]
    struct Count(#[inject(1)] u8);
    #[provider]
    #[provide(Count, |count: Count| Count(count.0 + 1))]
    struct Provider;
    // When
    let count = Provider.provide::<Count>();
    // Then
    assert_eq!(count.0, 2);
}

#[test]
fn provide_asking_for_another_type_should_get_the_last_source_of_that_type() {
    // Given
    #[provider]
    #[provide(u16, |x: u8| u16::from(x) + 100)]
    #[provide(u8, 2)]
    struct Provider(#[import] OneModule);
    // When
    let value = Provider(OneModule).provide::<u16>();
    // Then
    assert_eq!(value, 102);
}

#[test]
fn export_should_wrap_the_export_of_its_type_of_a_module_imported_before_its_module() {
    // Given
    #[injectable]
    #[provider]
    struct Provider(#[import] OneModule, #[import] TimesTenModule);
    let provider: Provider = init!();
    // When
    let (value, values) = (
        provider.provide::<u8>(),
        provider.iter::<u8>().collect::<Vec<_>>(),
    );
    // Then
    assert_eq!((value, values), (10, vec![1, 10]));
}

#[test]
fn export_asking_for_its_type_should_not_get_the_modules_imported_after_its_module() {
    // Given
    #[injectable]
    struct Count(#[inject(1)] u8);
    #[injectable]
    #[module]
    #[export(Count, |count: Count| Count(count.0 * 10))]
    struct TimesTen;
    #[injectable]
    #[module]
    #[export(Count, Count(5))]
    struct Five;
    #[injectable]
    #[provider]
    struct Provider(#[import] TimesTen, #[import] Five);
    let provider: Provider = init!();
    // When
    let counts = provider.iter::<Count>().map(|c| c.0).collect::<Vec<_>>();
    // Then
    assert_eq!(counts, [10, 5]);
}

#[test]
fn value_given_to_the_fields_of_a_struct_should_wrap_the_source_of_its_type_before_it() {
    // Given
    struct User(Box<dyn Greeter>);
    #[injectable]
    #[provider]
    #[provide(Box<dyn Greeter>, |inner: Box<dyn Greeter>| Box::new(Logged(inner)))]
    struct App {
        #[import]
        greeters: GreeterModule,
        #[inject(|greeter: Box<dyn Greeter>| User(greeter))]
        user: User,
    }
    #[provider]
    struct Outer;
    // When
    let app: App = Outer.provide();
    // Then
    assert_eq!(app.user.0.greet(), "[log] hello");
    assert_eq!(app.provide::<Box<dyn Greeter>>().greet(), "[log] hello");
}

#[test]
fn value_given_to_the_fields_of_a_struct_without_a_source_before_it_should_wrap_the_source_of_the_provider_creating_it()
 {
    // Given
    #[provider]
    #[provide(u8, 5)]
    struct Outer;
    #[injectable]
    #[provider]
    #[provide(u8, |x: u8| x + 1)]
    struct App {
        uses: Uses,
    }
    // When
    let app: App = Outer.provide();
    // Then
    assert_eq!(app.uses.0, 6);
}

#[test]
fn export_of_a_module_imported_by_a_field_should_wrap_the_export_of_its_type_of_a_module_imported_before()
 {
    // Given
    #[injectable]
    #[provider]
    struct App {
        #[import]
        one: OneModule,
        #[import]
        times_ten: TimesTenModule,
        uses: Uses,
    }
    #[provider]
    struct Outer;
    // When
    let app: App = Outer.provide();
    // Then
    assert_eq!((app.uses.0, app.provide::<u8>()), (10, 10));
}

#[test]
fn provide_in_a_scope_should_wrap_the_export_of_its_type_of_a_module() {
    // Given
    #[injectable]
    #[provider]
    #[provide(u8, |x: u8| x + 1)]
    #[scope(Uses)]
    struct Provider(#[import] OneModule);
    let provider: Provider = init!();
    // When
    let scope = provider.scope();
    // Then
    assert_eq!((scope.provide::<u8>(), scope.provide::<&Uses>().0), (2, 2));
}

#[test]
fn export_of_a_module_listed_in_init_should_wrap_the_export_of_its_type_of_a_module_listed_before()
{
    // When
    let uses: Uses = init!(OneModule, TimesTenModule);
    // Then
    assert_eq!(uses.0, 10);
}

#[test]
fn export_should_wrap_the_export_of_its_type_written_before_it_in_its_module() {
    // Given
    #[injectable]
    #[provider]
    struct Provider(#[import] OneModule, #[import] WrappingModule);
    let provider: Provider = init!();
    // When
    let (value, values, text) = (
        provider.provide::<u8>(),
        provider.iter::<u8>().collect::<Vec<_>>(),
        provider.provide::<String>(),
    );
    // Then
    assert_eq!((value, values), (20, vec![1, 2, 20]));
    assert_eq!(text, "<20>");
}

#[test]
fn export_asking_for_another_type_should_get_the_last_source_of_that_type_in_its_module() {
    // Given
    #[injectable]
    #[provider]
    struct Provider(#[import] OneModule, #[import] WrappingModule);
    let provider: Provider = init!();
    // When
    let values = provider.iter::<String>().collect::<Vec<_>>();
    // Then
    assert_eq!(values, ["20", "<20>"]);
}

#[test]
fn export_of_a_module_imported_by_a_field_should_wrap_the_export_of_its_type_written_before_it() {
    // Given
    #[injectable]
    #[provider]
    struct App {
        #[import]
        one: OneModule,
        #[import]
        wrapping: WrappingModule,
        uses: Uses,
    }
    #[provider]
    struct Outer;
    // When
    let app: App = Outer.provide();
    // Then
    assert_eq!(app.uses.0, 20);
}

#[test]
fn export_of_a_module_listed_in_init_should_wrap_the_export_of_its_type_written_before_it() {
    // When
    let uses: Uses = init!(OneModule, WrappingModule);
    // Then
    assert_eq!(uses.0, 20);
}

#[test]
fn export_of_a_generic_module_should_wrap_the_export_of_its_type_written_before_it() {
    // Given
    #[injectable]
    #[module]
    #[export(Vec<T>, vec![T::default()])]
    #[export(Vec<T>, |mut values: Vec<T>| { values.push(T::default()); values })]
    struct Values<T: Default>(#[inject(core::marker::PhantomData)] core::marker::PhantomData<T>);
    #[injectable]
    #[provider]
    struct Provider(#[import] Values<u8>);
    let provider: Provider = init!();
    // When
    let values = provider.provide::<Vec<u8>>();
    // Then
    assert_eq!(values, [0, 0]);
}
