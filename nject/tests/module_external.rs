use nject::{init, injectable, provider};
use nject_test_external::{Greeter, InternalDep};

#[test]
fn nested_modules_preserve_private_types_across_crates() {
    use nject_test_external::services::{Bundle, Client, bundle};
    #[provider]
    struct Consumer(#[import] Bundle);
    let app = Consumer(bundle());
    assert_eq!(app.provide::<u16>(), 4);
    assert_eq!(app.provide::<Client>().value(), 5);
}

#[test]
fn a_borrowed_alias_to_an_external_module_can_be_imported_alongside_another_module() {
    use nject_test_external::api::{ConfigModule, InternalModule};
    type Shared<'a> = &'a InternalModule<String>;
    #[provider]
    struct P<'a>(#[import] ConfigModule, #[import] Shared<'a>);
    let m: InternalModule<String> = init!();
    let p = P(init!(), &m);
    assert_eq!(p.provide::<&InternalDep>().value(), 42);
    assert_eq!(p.provide::<u16>(), 2);
}

#[test]
fn external_field_exports_of_foreign_and_generic_types_are_provided_by_an_external_provider() {
    use nject::module;
    use nject_test_external::fields::{NamedModule, Pair};
    #[module]
    #[export(u8, 1)]
    struct Local;

    let pair: Pair<NamedModule<u32>, Local> = Pair(init!(), Local);
    let scope = pair.scope(2);
    assert_eq!(
        (
            pair.provide::<&String>().as_str(),
            *pair.provide::<&u32>(),
            pair.provide::<u8>(),
            *scope.provide::<&u8>(),
            scope.provide::<&String>().as_str(),
        ),
        ("external", 0, 1, 2, "external")
    );
    // Field exports are iterated too.
    assert_eq!(pair.iter::<&u32>().copied().collect::<Vec<_>>(), [0]);
    assert_eq!(pair.iter::<u8>().collect::<Vec<_>>(), [1]);
}

#[test]
fn public_apis_can_provide_private_types_across_crates() {
    use nject_test_external::services::{self, Facade, LibraryModule};
    let p = services::provider();
    assert_eq!(p.provide::<u8>(), 2);
    assert_eq!(p.scope(0).provide::<Facade>().value(), 3);

    #[provider]
    struct Consumer(#[import] LibraryModule);
    assert_eq!(Consumer(services::module()).provide::<Facade>().value(), 4);
}

#[test]
fn provide_with_re_exported_external_module_should_export_its_members_correctly() {
    // Given
    #[injectable]
    #[provider]
    struct Provider(#[import] nject_test_external::Module<i64>);
    let provider: Provider = init!();
    // When
    let greeter = provider.provide::<&dyn Greeter>();
    let values = provider.provide::<Vec<i64>>();
    // Then
    assert_eq!(greeter.greet(), "external");
    assert!(values.is_empty());
}

#[test]
fn provide_with_renamed_external_module_should_export_its_members_correctly() {
    // Given
    #[injectable]
    #[provider]
    struct Provider(#[import] nject_test_external::api::ConfigModule);
    let provider: Provider = init!();
    // When
    let value = provider.provide::<u16>();
    let token = provider.provide::<nject_test_external::api::Token>();
    // Then
    assert_eq!(value, 2);
    assert_eq!(token, nject_test_external::api::Token(3));
}

#[test]
fn provide_with_generic_external_module_with_internal_exports_should_export_its_members_correctly()
{
    // Given
    #[injectable]
    #[provider]
    struct Provider(#[import] nject_test_external::api::InternalModule<String>);
    let provider: Provider = init!();
    // When
    let dep = provider.provide::<&InternalDep>();
    // Then
    assert_eq!(dep.value(), 42);
}

#[test]
fn provide_with_external_modules_sharing_the_same_name_should_export_their_members_correctly() {
    // Given
    mod local {
        use nject::{injectable, module};

        #[injectable]
        #[module]
        #[export(u8, 1)]
        pub struct Module;
    }
    #[injectable]
    #[provider]
    struct Provider(
        #[import] local::Module,
        #[import] nject_test_external::Module<u32>,
        #[import] nject_test_external::api::ConfigModule,
    );
    let provider: Provider = init!();
    // When
    let local_value = provider.provide::<u8>();
    let external_value = provider.provide::<u16>();
    let greeter = provider.provide::<&dyn Greeter>();
    // Then
    assert_eq!(local_value, 1);
    assert_eq!(external_value, 2);
    assert_eq!(greeter.greet(), "external");
}
