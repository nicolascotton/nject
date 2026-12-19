use crate::sub::Greeter;
use nject::{init, injectable, module, provider};
use std::rc::Rc;

#[test]
fn provide_with_simple_module_should_export_its_members_correctly() {
    // Given
    #[injectable]
    #[provider]
    struct Provider(#[import] sub::SimpleModule);
    let provider: Provider = init!();
    // When
    let facade = provider.provide::<sub::SimpleFacade>();
    // Then
    assert_eq!(facade, sub::expected_simple_facade(&provider.0));
}

#[test]
fn provide_with_ref_to_module_should_export_its_members_correctly() {
    // Given
    #[injectable]
    #[provider]
    struct Provider<'a>(#[import] &'a sub::SimpleModule);
    let module: sub::SimpleModule = init!();
    let provider = Provider(&module);
    // When
    let facade = provider.provide::<sub::SimpleFacade>();
    // Then
    assert_eq!(facade, sub::expected_simple_facade(provider.0));
}

#[test]
fn provide_with_generic_module_should_export_its_members_correctly() {
    // Given
    #[injectable]
    #[provider]
    #[provide(&'prov i32, &self.0)]
    struct SeedProvider(#[inject(123)] i32);
    #[injectable]
    #[provider]
    struct Provider<'a, T>(#[import] sub::GenericModule<'a, T>);
    let init_prov: SeedProvider = init!();
    let provider = init_prov.provide::<Provider<i32>>();
    // When
    let facade = provider.provide::<sub::GenericFacade<_>>();
    // Then
    assert_eq!(facade, sub::expected_generic_facade(&provider.0));
}

#[test]
fn provide_with_module_with_ref_dep_should_export_its_members_correctly() {
    // Given
    #[injectable]
    #[provider]
    struct Provider<'a>(#[import] sub::ModuleWithRef<'a>);
    let provider: Provider = init!();
    // When
    let facade = provider.provide::<sub::SimpleRefFacade>();
    // Then
    assert_eq!(facade, sub::expected_simple_ref_facade(&provider.0));
}

#[test]
fn provide_with_module_with_dyn_dep_should_export_its_members_correctly() {
    // Given
    #[injectable]
    #[provider]
    struct Provider(#[import] sub::DynDepModule);
    let provider: Provider = init!();
    // When
    let dep = provider.provide::<&dyn Greeter>();
    // Then
    assert_eq!(dep.greet(), sub::GreeterOne.greet());
}

#[test]
fn provide_with_module_with_dyn_dep_and_auto_trait_should_export_its_members_correctly() {
    // Given
    #[injectable]
    #[provider]
    struct Provider(#[import] sub::DynSendDepModule);
    let provider: Provider = init!();
    // When
    let dep = provider.provide::<&(dyn Greeter + Send)>();
    // Then
    assert_eq!(dep.greet(), sub::GreeterOne.greet());
}

#[injectable]
#[module]
#[export(Rc<i32>, self.0.clone())]
struct TestModule1(#[inject(Rc::new(123))] Rc<i32>);

#[test]
fn provide_with_module_with_external_type_export_with_simple_factory_should_provide_its_members_correctly()
 {
    // Given
    #[injectable]
    #[provider]
    struct Provider(#[import] TestModule1);
    let provider: Provider = init!();
    // When
    let dep = provider.provide::<Rc<i32>>();
    // Then
    assert_eq!(*dep, 123);
}

#[test]
fn provide_with_module_with_external_type_export_with_complex_factory_should_provide_its_members_correctly()
 {
    // Given
    #[injectable]
    #[module]
    #[export(Box<i32>, |x: i32| Box::new(x))]
    struct TestModule2;
    #[injectable]
    #[provider]
    #[provide(i32, 123)]
    struct Provider(#[import] TestModule2);
    let provider: Provider = init!();
    // When
    let dep = provider.provide::<Box<i32>>();
    // Then
    assert_eq!(*dep, 123);
}

#[test]
fn provide_with_module_with_ref_external_type_export_should_provide_its_members_correctly() {
    // Given
    #[injectable]
    #[module]
    #[export(&'prov i32, &self.0)]
    struct TestModule3(#[inject(123)] i32);
    #[injectable]
    #[provider]
    struct Provider(#[import] TestModule3);
    let provider: Provider = init!();
    // When
    let dep = provider.provide::<&i32>();
    // Then
    assert_eq!(dep, &123);
}

#[test]
fn provide_with_module_with_factory_internal_export_should_provide_its_members_correctly() {
    // Given
    #[derive(Debug, PartialEq)]
    struct Ref<T: PartialEq>(Rc<T>);
    #[injectable]
    #[module]
    struct Module(
        #[inject(Rc::new(123))]
        #[export(Ref<i32>, |x| Ref(x.clone()))]
        Rc<i32>,
        #[inject(Ref(Rc::new(456)))]
        #[export(&'prov Ref<i32>, |x| &x)]
        Ref<i32>,
    );
    #[injectable]
    #[provider]
    struct Provider(#[import] Module);
    let provider: Provider = init!();
    // When
    let dep = provider.provide::<Ref<i32>>();
    let dep_ref = provider.provide::<&Ref<i32>>();
    // Then
    assert_eq!(dep, Ref(Rc::new(123)));
    assert!(Rc::ptr_eq(&dep.0, &provider.0.0));
    assert_eq!(*dep_ref.0, *provider.0.1.0);
}

#[test]
fn provide_with_modules_sharing_the_same_name_should_export_their_members_correctly() {
    // Given
    #[injectable]
    #[provider]
    struct Provider(
        #[import] same_name_one::Module,
        #[import] same_name_two::Module,
    );
    let provider: Provider = init!();
    // When
    let one = provider.provide::<u8>();
    let two = provider.provide::<u16>();
    // Then
    assert_eq!(one, 1);
    assert_eq!(two, 2);
}

#[test]
fn provide_with_module_imported_through_a_use_alias_should_export_its_members_correctly() {
    // Given
    use crate::same_name_one::Module as AliasedModule;
    #[injectable]
    #[provider]
    struct Provider(#[import] AliasedModule);
    let provider: Provider = init!();
    // When
    let value = provider.provide::<u8>();
    // Then
    assert_eq!(value, 1);
}

#[test]
fn provide_with_generic_module_with_public_exports_should_substitute_its_generic_args() {
    // Given
    #[injectable]
    #[provider]
    #[provide(i32, 123)]
    struct Provider<'a>(#[import] sub::GenericPublicModule<'a, i32, 3>);
    let value = String::from("borrowed");
    let provider = Provider(sub::GenericPublicModule::new(&value));
    // When
    let boxed = provider.provide::<Box<i32>>();
    let array = provider.provide::<[i32; 3]>();
    let str_ref = provider.provide::<&str>();
    // Then
    assert_eq!(*boxed, 123);
    assert_eq!(array, [0; 3]);
    assert_eq!(str_ref, "borrowed");
}

#[test]
fn provide_with_generic_module_with_params_named_like_paths_or_assoc_types_should_only_substitute_params()
 {
    // Given
    #[injectable]
    #[provider]
    #[provide(i32, 5)]
    struct Provider(#[import] sub::ShadowingModule<i32, u8>);
    let provider: Provider = init!();
    // When
    let iter = provider.provide::<Box<dyn Iterator<Item = i32>>>();
    let option = provider.provide::<Option<u8>>();
    // Then
    assert_eq!(iter.collect::<Vec<_>>(), vec![5]);
    assert_eq!(option, Some(0));
}

#[test]
fn provide_with_same_generic_module_imported_twice_should_export_both_instantiations() {
    // Given
    #[injectable]
    #[provider]
    #[provide(&'prov i32, &123)]
    #[provide(&'prov u8, &45)]
    struct SeedProvider;
    #[injectable]
    #[provider]
    struct Provider<'a>(
        #[import] sub::GenericModule<'a, i32>,
        #[import] sub::GenericModule<'a, u8>,
    );
    let provider = SeedProvider.provide::<Provider>();
    // When
    let facade_i32 = provider.provide::<sub::GenericFacade<i32>>();
    let facade_u8 = provider.provide::<sub::GenericFacade<u8>>();
    // Then
    assert_eq!(facade_i32, sub::expected_generic_facade(&provider.0));
    assert_eq!(facade_u8, sub::expected_generic_facade(&provider.1));
}

#[test]
fn provide_with_generic_module_with_internal_exports_not_using_its_generics_should_export_its_members_correctly()
 {
    // Given
    #[injectable]
    #[provider]
    struct Provider(#[import] sub::GenericInternalModule<String, 2>);
    let provider: Provider = init!();
    // When
    let facade = provider.provide::<sub::GenericInternalFacade>();
    let token = provider.provide::<sub::Token>();
    // Then
    assert_eq!(facade, sub::expected_generic_internal_facade(&provider.0));
    assert_eq!(token, sub::Token(7));
}

#[test]
fn provide_with_generic_provider_importing_generic_module_with_internal_exports_should_export_its_members_correctly()
 {
    // Given
    #[injectable]
    #[provider]
    struct Provider<'a, T>(#[import] &'a sub::GenericInternalModule<T, 2>);
    let module: sub::GenericInternalModule<Vec<u8>, 2> = init!();
    let provider = Provider(&module);
    // When
    let facade = provider.provide::<sub::GenericInternalFacade>();
    // Then
    assert_eq!(facade, sub::expected_generic_internal_facade(&module));
}

#[test]
fn provide_with_scope_and_generic_module_with_internal_exports_should_export_its_members_correctly()
{
    // Given
    #[injectable]
    #[provider]
    #[scope(#[import] same_name_one::Module)]
    struct Provider(#[import] sub::GenericInternalModule<String, 2>);
    let provider: Provider = init!();
    let scope = provider.scope();
    // When
    let root_facade = provider.provide::<sub::GenericInternalFacade>();
    let scope_facade = scope.provide::<sub::GenericInternalFacade>();
    // Then
    assert_eq!(
        root_facade,
        sub::expected_generic_internal_facade(&provider.0)
    );
    assert_eq!(
        scope_facade,
        sub::expected_generic_internal_facade(&provider.0)
    );
    assert_eq!(scope.provide::<u8>(), 1);
}

#[test]
fn provide_with_module_with_relative_export_types_should_resolve_them_in_the_module_scope() {
    // Given
    let provider: elsewhere::RelativeProvider = init!();
    // When
    let greeter = provider.provide::<Rc<dyn Greeter>>();
    let module = provider.provide::<&relative::RelativeModule>();
    let other_module = provider.provide::<&relative::OtherSelfModule>();
    // Then
    assert_eq!(greeter.greet(), "One");
    assert!(std::ptr::eq(module, &provider.0));
    assert!(std::ptr::eq(other_module, &provider.1));
}

#[test]
fn iter_with_modules_exporting_the_same_relative_type_should_merge_them() {
    // Given
    let provider: elsewhere::MergeProvider = init!();
    // When
    let greetings = provider
        .iter::<&dyn Greeter>()
        .map(|g| g.greet())
        .collect::<Vec<_>>();
    let last = provider.provide::<&dyn Greeter>();
    // Then
    assert_eq!(greetings, vec!["First", "Second"]);
    assert_eq!(last.greet(), "Second");
}

#[test]
fn provide_with_same_generic_module_with_public_exports_imported_twice_should_export_both_instantiations()
 {
    // Given
    #[injectable]
    #[provider]
    #[provide(i32, 1)]
    #[provide(u8, 2)]
    struct Provider<'a>(
        #[import] sub::GenericPublicModule<'a, i32, 3>,
        #[import] sub::GenericPublicModule<'a, u8, 2>,
    );
    let (first, second) = (String::from("first"), String::from("second"));
    let provider = Provider(
        sub::GenericPublicModule::new(&first),
        sub::GenericPublicModule::new(&second),
    );
    // When
    let boxed_i32 = provider.provide::<Box<i32>>();
    let boxed_u8 = provider.provide::<Box<u8>>();
    let array_i32 = provider.provide::<[i32; 3]>();
    let array_u8 = provider.provide::<[u8; 2]>();
    let strs = provider.iter::<&str>().collect::<Vec<_>>();
    let module_i32 = provider.provide::<&sub::GenericPublicModule<i32, 3>>();
    let module_u8 = provider.provide::<&sub::GenericPublicModule<u8, 2>>();
    // Then
    assert!(std::ptr::eq(module_i32, &provider.0));
    assert!(std::ptr::eq(module_u8, &provider.1));
    assert_eq!((*boxed_i32, *boxed_u8), (1, 2));
    assert_eq!((array_i32, array_u8), ([0; 3], [0; 2]));
    assert_eq!(strs, vec!["first", "second"]);
}

#[test]
fn provide_with_generic_module_exporting_references_to_its_params_should_export_them() {
    // Given
    #[injectable]
    #[provider]
    struct Provider(#[import] sub::RefModule<i32>);
    let provider = Provider(sub::RefModule(7));
    // When
    let value = provider.provide::<&i32>();
    let module = provider.provide::<&sub::RefModule<i32>>();
    // Then
    assert!(std::ptr::eq(value, &provider.0.0));
    assert!(std::ptr::eq(module, &provider.0));
}

#[test]
fn provide_with_generic_provider_importing_generic_module_exporting_references_should_export_them()
{
    // Given
    #[provider]
    struct Provider<T>(#[import] sub::SliceModule<T>);
    let provider = Provider(sub::SliceModule(vec![String::from("value")]));
    // When
    let values = provider.provide::<&[String]>();
    let module = provider.provide::<&sub::SliceModule<String>>();
    let all_values = provider.iter::<&[String]>().collect::<Vec<_>>();
    // Then
    assert!(std::ptr::eq(values, provider.0.0.as_slice()));
    assert!(std::ptr::eq(module, &provider.0));
    assert_eq!(all_values, vec![["value"]]);
}

#[test]
fn iter_with_identical_modules_generated_by_a_declarative_macro_should_export_both() {
    // Given
    #[injectable]
    #[provider]
    struct Provider(
        #[import] macro_generated_one::Module,
        #[import] macro_generated_two::Module,
    );
    let provider: Provider = init!();
    // When
    let values = provider.iter::<u32>().collect::<Vec<_>>();
    // Then
    assert_eq!(values, vec![7, 7]);
}

#[test]
fn iter_with_modules_spelling_the_same_type_differently_should_merge_them() {
    // Given
    #[injectable]
    #[provider]
    struct Provider(
        #[import] merge_first::Module,
        #[import] spelled::FullPathModule,
    );
    let provider: Provider = init!();
    // When
    let greetings = provider
        .iter::<&dyn Greeter>()
        .map(|g| g.greet())
        .collect::<Vec<_>>();
    let last = provider.provide::<&dyn Greeter>();
    // Then
    assert_eq!(greetings, vec!["First", "Full path"]);
    assert_eq!(last.greet(), "Full path");
}

#[test]
fn iter_with_module_spelling_the_same_type_differently_should_merge_them() {
    // Given
    #[injectable]
    #[provider]
    struct Provider(#[import] spelled::BoundsModule);
    let provider: Provider = init!();
    // When
    let greetings = provider
        .iter::<Box<dyn Greeter + Send>>()
        .map(|g| g.greet().to_owned())
        .collect::<Vec<_>>();
    let last = provider.provide::<Box<dyn Send + Greeter>>();
    // Then
    assert_eq!(greetings, vec!["One", "Full path"]);
    assert_eq!(last.greet(), "Full path");
}

#[test]
fn iter_with_generic_module_imported_with_differently_spelled_args_should_merge_its_exports() {
    // Given
    #[injectable]
    #[provider]
    #[provide(i32, 5)]
    struct Provider<'a>(
        #[import] sub::GenericPublicModule<'a, i32, 3>,
        #[import] spelled::BoxedI32Module,
    );
    let provider = Provider(
        sub::GenericPublicModule::new("value"),
        spelled::BoxedI32Module,
    );
    // When
    let values = provider.iter::<Box<i32>>().map(|b| *b).collect::<Vec<_>>();
    // Then
    assert_eq!(values, vec![5, 9]);
}

#[test]
fn provide_with_different_types_of_the_same_name_renamed_with_an_alias_should_export_both() {
    // Given
    #[injectable]
    #[provider]
    struct Provider(#[import] db::Module, #[import] http::Module);
    let provider: Provider = init!();
    // When
    let db_config = provider.provide::<db::Config>();
    let http_config = provider.provide::<http::Config>();
    // Then
    assert_eq!((db_config.0, http_config.0), ("db", "http"));
}

#[test]
fn provide_attr_should_win_over_an_export_of_the_same_type_and_be_iterated_after_it() {
    // Given
    #[injectable]
    #[module]
    #[export(u8, 1)]
    struct OverriddenModule;
    #[injectable]
    #[provider]
    #[provide(u8, 2)]
    struct Provider(#[import] OverriddenModule);
    let provider: Provider = init!();
    // When
    let provided = provider.provide::<u8>();
    let iterated = provider.iter::<u8>().collect::<Vec<_>>();
    // Then
    assert_eq!(provided, 2);
    assert_eq!(iterated, vec![1, 2]);
}

#[test]
fn provide_with_a_module_exporting_different_types_of_the_same_name_should_give_both() {
    // Given
    #[injectable]
    #[module]
    // Written on the same struct, the types are told apart by their paths.
    #[export(db::Config, db::Config("db"))]
    #[export(http::Config, http::Config("http"))]
    struct ConfigsModule;
    #[injectable]
    #[provider]
    struct Provider(#[import] ConfigsModule);
    let provider: Provider = init!();
    // When
    let configs = (
        provider.provide::<db::Config>().0,
        provider.provide::<http::Config>().0,
    );
    let counts = (
        provider.iter::<db::Config>().count(),
        provider.iter::<http::Config>().count(),
    );
    // Then
    assert_eq!(configs, ("db", "http"));
    assert_eq!(counts, (1, 1));
}

#[test]
fn provide_attrs_of_different_types_of_the_same_name_should_give_both() {
    // Given
    #[provider]
    #[provide(db::Config, db::Config("db"))]
    #[provide(http::Config, http::Config("http"))]
    struct Provider {
        #[provide]
        db: db::Config,
        #[provide]
        http: http::Config,
    }
    let provider = Provider {
        db: db::Config("db field"),
        http: http::Config("http field"),
    };
    // When
    let values = (
        provider.provide::<db::Config>().0,
        provider.provide::<http::Config>().0,
    );
    let fields = (
        provider.provide::<&db::Config>().0,
        provider.provide::<&http::Config>().0,
    );
    // Then
    assert_eq!(values, ("db", "http"));
    assert_eq!(fields, ("db field", "http field"));
}

#[test]
fn provide_attr_of_a_type_named_like_an_export_renamed_with_an_alias_should_give_both() {
    // Given
    #[injectable]
    #[provider]
    // Merged with the export of `db::Config` by name, unless renamed.
    #[provide(http::HttpConfig, http::Config("provided"))]
    struct Provider(#[import] db::Module);
    let provider: Provider = init!();
    // When
    let db_config = provider.provide::<db::Config>();
    let http_config = provider.provide::<http::Config>();
    // Then
    assert_eq!((db_config.0, http_config.0), ("db", "provided"));
}

/// Exports of types spelled differently than in `merge_first`, `merge_second` and `sub`.
mod spelled {
    use nject::{injectable, module};

    #[injectable]
    struct FullPath;

    impl crate::sub::Greeter for FullPath {
        fn greet(&self) -> &str {
            "Full path"
        }
    }

    #[injectable]
    #[module]
    #[export(&'prov dyn crate::sub::Greeter, &self.0)]
    pub struct FullPathModule(FullPath);

    // Exports of a module are merged by written type, ignoring the syntax that doesn't change it
    // (here, the order of the bounds). Paths must be written the same way.
    #[injectable]
    #[module]
    #[export(Box<dyn crate::sub::Greeter + Send>, Box::new(crate::sub::GreeterOne))]
    #[export(Box<dyn Send + crate::sub::Greeter>, Box::new(FullPath))]
    pub struct BoundsModule;

    #[injectable]
    #[module]
    #[export(::std::boxed::Box<i32>, Box::new(9))]
    pub struct BoxedI32Module;
}

/// Different types named `Config`: `http` renames its own with a type alias.
mod db {
    pub struct Config(pub &'static str);

    #[nject::injectable]
    #[nject::module]
    #[export(Config, Config("db"))]
    pub struct Module;
}

mod http {
    pub struct Config(pub &'static str);
    pub type HttpConfig = Config;

    #[nject::injectable]
    #[nject::module]
    #[export(HttpConfig, Config("http"))]
    pub struct Module;
}

/// Expands to the same tokens, with the same source locations, at each use. The module macro
/// names must still be unique (they are derived from the span, including its expansion).
macro_rules! define_identical_module {
    () => {
        #[nject::injectable]
        #[nject::module]
        #[export(u32, 7)]
        pub struct Module;
    };
}

mod macro_generated_one {
    define_identical_module!();
}

mod macro_generated_two {
    define_identical_module!();
}

/// Exports written with paths only valid in this module.
mod relative {
    use crate::sub::{Greeter, GreeterOne};
    use nject::{injectable, module};
    use std::rc::Rc;

    #[injectable]
    #[module]
    #[export(Rc<dyn Greeter>, Rc::new(GreeterOne))]
    #[export(&'prov Self, self)]
    pub struct RelativeModule;

    #[injectable]
    #[module]
    #[export(&'prov Self, self)]
    pub struct OtherSelfModule;
}

mod merge_first {
    use crate::sub::Greeter;
    use nject::{injectable, module};

    #[injectable]
    struct First;

    impl Greeter for First {
        fn greet(&self) -> &str {
            "First"
        }
    }

    #[injectable]
    #[module]
    #[export(&'prov dyn Greeter, &self.0)]
    pub struct Module(First);
}

mod merge_second {
    use crate::sub::Greeter;
    use nject::{injectable, module};

    #[injectable]
    struct Second;

    impl Greeter for Second {
        fn greet(&self) -> &str {
            "Second"
        }
    }

    #[injectable]
    #[module]
    #[export(&'prov dyn Greeter, &self.0)]
    pub struct Module(Second);
}

/// Providers declared where neither `Rc` nor `Greeter` are in scope.
mod elsewhere {
    use nject::{injectable, provider};

    #[injectable]
    #[provider]
    pub struct RelativeProvider(
        #[import] pub super::relative::RelativeModule,
        #[import] pub super::relative::OtherSelfModule,
    );

    #[injectable]
    #[provider]
    pub struct MergeProvider(
        #[import] super::merge_first::Module,
        #[import] super::merge_second::Module,
    );
}

mod same_name_one {
    use nject::{injectable, module};

    #[injectable]
    #[module]
    #[export(u8, 1)]
    pub struct Module;
}

mod same_name_two {
    use nject::{injectable, module};

    #[injectable]
    #[module]
    #[export(u16, 2)]
    pub struct Module;
}

mod sub {
    use nject::{injectable, module};

    pub trait Greeter {
        fn greet(&self) -> &str;
    }

    #[injectable]
    pub struct GreeterOne;

    impl Greeter for GreeterOne {
        fn greet(&self) -> &str {
            "One"
        }
    }

    static REF_DEP: &SimpleRefDep = &SimpleRefDep(123);

    #[derive(PartialEq, Debug)]
    #[injectable]
    struct SimpleDep(#[inject(123)] i32);

    #[derive(PartialEq, Debug)]
    #[injectable]
    struct SimpleRefDep(#[inject(123)] i32);

    #[derive(PartialEq, Debug)]
    #[injectable]
    pub struct SimpleFacade<'a>(&'a SimpleDep);

    #[derive(PartialEq, Debug)]
    #[injectable]
    pub struct SimpleRefFacade<'a>(&'a SimpleRefDep);

    #[injectable]
    #[module]
    pub struct SimpleModule {
        #[export]
        hidden: SimpleDep,
    }

    #[injectable]
    #[module]
    pub struct DynDepModule {
        #[export(dyn Greeter)]
        dyn_dep: GreeterOne,
    }

    #[injectable]
    #[module]
    pub struct DynSendDepModule {
        #[export(dyn Greeter + Send)]
        dyn_dep: GreeterOne,
    }

    #[derive(PartialEq, Debug)]
    #[injectable]
    struct GenericDep<'a, T>(&'a T);

    #[derive(PartialEq, Debug)]
    #[injectable]
    pub struct GenericFacade<'a, T>(&'a GenericDep<'a, T>);

    #[injectable]
    #[module]
    pub struct GenericModule<'a, T> {
        #[export]
        hidden: GenericDep<'a, T>,
    }

    #[injectable]
    #[module]
    pub struct ModuleWithRef<'a> {
        #[export]
        #[inject(REF_DEP)]
        hidden: &'a SimpleRefDep,
    }

    #[injectable]
    #[module]
    #[export(Box<T>, |x: T| Box::new(x))]
    #[export([T; N], [T::default(); N])]
    #[export(&'a str, self.0)]
    #[export(&'prov Self, self)]
    pub struct GenericPublicModule<'a, T: Default + Copy, const N: usize>(&'a str, [T; N]);

    impl<'a, T: Default + Copy, const N: usize> GenericPublicModule<'a, T, N> {
        pub fn new(value: &'a str) -> Self {
            Self(value, [T::default(); N])
        }
    }

    /// Generic params named like an associated type (`Item`) and a path segment (`Option`).
    #[injectable]
    #[module]
    #[export(
        Box<dyn Iterator<Item = Item>>,
        |x: Item| Box::new(core::iter::once(x))
    )]
    #[export(core::option::Option<Option>, Some(Option::default()))]
    pub struct ShadowingModule<Item: 'static, Option: Default> {
        #[inject(core::marker::PhantomData)]
        marker: core::marker::PhantomData<(Item, Option)>,
    }

    #[derive(PartialEq, Debug)]
    #[injectable]
    struct GenericInternalDep(#[inject(456)] i32);

    #[injectable]
    struct InternalCounter(#[inject(7)] u32);

    #[derive(PartialEq, Debug)]
    pub struct Token(pub u32);

    #[derive(PartialEq, Debug)]
    #[injectable]
    pub struct GenericInternalFacade<'a>(&'a GenericInternalDep, Token);

    /// Exports borrowing a generic param and the module itself.
    #[module]
    #[export(&'prov T, &self.0)]
    #[export(&'prov Self, self)]
    pub struct RefModule<T>(pub T);

    #[module]
    #[export(&'prov [T], &self.0)]
    #[export(&'prov Self, self)]
    pub struct SliceModule<T>(pub Vec<T>);

    /// Field exports that do not mention `T` nor `N`.
    #[injectable]
    #[module]
    pub struct GenericInternalModule<T, const N: usize> {
        #[export]
        hidden: GenericInternalDep,
        #[export(Token, |x| Token(x.0))]
        counter: InternalCounter,
        #[inject(core::marker::PhantomData)]
        marker: core::marker::PhantomData<[T; N]>,
    }

    pub fn expected_generic_internal_facade<T, const N: usize>(
        module: &GenericInternalModule<T, N>,
    ) -> GenericInternalFacade<'_> {
        GenericInternalFacade(&module.hidden, Token(module.counter.0))
    }

    pub fn expected_simple_facade<'a>(module: &'a SimpleModule) -> SimpleFacade<'a> {
        SimpleFacade(&module.hidden)
    }

    pub fn expected_simple_ref_facade<'a>(module: &'a ModuleWithRef) -> SimpleRefFacade<'a> {
        SimpleRefFacade(module.hidden)
    }

    pub fn expected_generic_facade<'a, T>(
        module: &'a GenericModule<'a, T>,
    ) -> GenericFacade<'a, T> {
        GenericFacade(&module.hidden)
    }
}

#[test]
fn provide_with_generic_module_imported_with_a_trailing_comma_should_export_its_members() {
    // Given
    #[injectable]
    #[module]
    #[export(Option<T>, None)]
    struct OptionModule<T>(#[inject(core::marker::PhantomData)] core::marker::PhantomData<T>);

    #[injectable]
    #[provider]
    #[rustfmt::skip]
    struct Provider(#[import] OptionModule<u8,>);
    let provider: Provider = init!();
    // When
    let value = provider.provide::<Option<u8>>();
    // Then
    assert_eq!(value, None);
}

#[test]
fn provide_with_same_generic_module_exporting_an_associated_type_imported_twice_should_export_both()
{
    // Given
    trait Source {
        type Out;
        fn out() -> Self::Out;
    }
    struct Byte;
    impl Source for Byte {
        type Out = u8;
        fn out() -> u8 {
            1
        }
    }
    struct Word;
    impl Source for Word {
        type Out = u16;
        fn out() -> u16 {
            2
        }
    }

    #[injectable]
    #[module]
    #[export(T::Out, T::out())]
    struct SourceModule<T: Source>(
        #[inject(core::marker::PhantomData)] core::marker::PhantomData<T>,
    );

    #[injectable]
    #[provider]
    struct Provider(#[import] SourceModule<Byte>, #[import] SourceModule<Word>);
    let provider: Provider = init!();
    // When
    let byte = provider.provide::<u8>();
    let word = provider.provide::<u16>();
    // Then
    assert_eq!(byte, 1);
    assert_eq!(word, 2);
}

#[test]
fn iter_with_identical_modules_generated_in_a_macro_repetition_should_export_both() {
    // Given
    macro_rules! define_modules {
        ($($name:ident),*) => {
            $(
                mod $name {
                    use nject::{injectable, module};

                    #[injectable]
                    #[module]
                    #[export(u8, 1)]
                    pub struct Module;
                }
            )*
        };
    }
    define_modules!(first, second);

    #[injectable]
    #[provider]
    struct Provider(#[import] first::Module, #[import] second::Module);
    let provider: Provider = init!();
    // When
    let values = provider.iter::<u8>().collect::<Vec<_>>();
    // Then
    assert_eq!(values, vec![1, 1]);
}

#[test]
fn provide_with_generic_module_with_defaults_should_use_them_for_omitted_args() {
    // Given
    #[injectable]
    #[module]
    #[export(Vec<T>, vec![T::default(); N])]
    struct DefaultModule<T: Default + Clone = u8, const N: usize = 2>(
        #[inject(core::marker::PhantomData)] core::marker::PhantomData<T>,
    );

    #[injectable]
    #[module]
    #[export(Vec<u8>, vec![7])]
    struct BytesModule;

    #[injectable]
    #[provider]
    struct Provider(
        #[import] DefaultModule,
        #[import] DefaultModule<u16>,
        #[import] DefaultModule<u32, 3>,
        #[import] BytesModule,
    );
    let provider: Provider = init!();
    // When
    let bytes = provider.iter::<Vec<u8>>().collect::<Vec<_>>();
    let words = provider.provide::<Vec<u16>>();
    let dwords = provider.provide::<Vec<u32>>();
    // Then
    assert_eq!(bytes, vec![vec![0, 0], vec![7]]);
    assert_eq!(words, vec![0, 0]);
    assert_eq!(dwords, vec![0, 0, 0]);
}

#[test]
fn provide_with_prelude_names_shadowed_should_export_module_members() {
    // Given
    #[allow(dead_code)]
    struct Iterator;
    #[allow(dead_code)]
    struct Option;
    #[allow(dead_code)]
    struct Some;
    #[allow(unused_macros)]
    macro_rules! unreachable {
        () => {};
    }

    #[injectable]
    #[module]
    #[export(u8, 1)]
    #[export(u8, 2)]
    struct ShadowModule;

    #[injectable]
    #[provider]
    #[scope(#[import] ShadowScopeModule)]
    struct Provider(#[import] ShadowModule);

    #[injectable]
    #[module]
    #[export(u16, 3)]
    struct ShadowScopeModule;
    let provider: Provider = init!();
    // When
    let values = provider.iter::<u8>().collect::<Vec<_>>();
    let scoped = provider.scope().provide::<u16>();
    // Then
    assert_eq!(values, vec![1, 2]);
    assert_eq!(scoped, 3);
}

#[test]
fn provide_with_a_local_item_named_nject_should_export_module_members() {
    // Given
    #[allow(dead_code)]
    mod nject {}

    #[injectable]
    struct LocalDep;

    #[injectable]
    #[module]
    #[export(u8, 1)]
    struct LocalModule(#[export] LocalDep);

    #[injectable]
    #[module]
    #[export(u16, 2)]
    struct LocalScopeModule;

    #[injectable]
    #[provider]
    #[provide(i32, 3)]
    #[scope(#[import] LocalScopeModule)]
    struct Provider(#[import] LocalModule);

    #[injectable]
    struct LocalFacade<'a>(&'a LocalDep, u8);
    let provider: Provider = init!(LocalModule);
    // When
    let facade = provider.provide::<LocalFacade>();
    let scoped = provider.scope().provide::<u16>();
    let provided = provider.provide::<i32>();
    // Then
    assert!(core::ptr::eq(facade.0, &provider.0.0));
    assert_eq!(facade.1, 1);
    assert_eq!(scoped, 2);
    assert_eq!(provided, 3);
}
#[test]
fn a_stack_provider_can_borrow_a_static_data_module_briefly() {
    struct Local(usize);
    #[module]
    #[export(usize, self.0.len())]
    struct M<'a>(&'a str, #[export] Local);
    #[provider]
    struct P(#[import] M<'static>);

    let p = P(M("abc", Local(4)));
    assert_eq!(p.provide::<usize>(), 3);
    assert_eq!(p.iter::<usize>().collect::<Vec<_>>(), [3]);
    assert_eq!(p.provide::<&Local>().0, 4);
}

#[test]
fn omitted_defaults_resolve_through_previous_parameters() {
    use core::marker::PhantomData;
    #[module]
    #[export(Option<V>, None)]
    struct M<T, U = T, V = Vec<U>>(PhantomData<(T, U, V)>);
    #[module]
    #[export(Option<Vec<u8>>, Some(vec![1]))]
    struct Bytes;
    #[provider]
    struct P(#[import] M<u8>, #[import] M<u16>, #[import] Bytes);

    let p = P(M(PhantomData), M(PhantomData), Bytes);
    assert_eq!(
        p.iter::<Option<Vec<u8>>>().collect::<Vec<_>>(),
        [None, Some(vec![1])]
    );
    assert_eq!(p.provide::<Option<Vec<u16>>>(), None);
}

#[test]
fn bounded_and_const_generic_providers_can_iterate_over_exports() {
    #[module]
    #[export([T; N], self.0.clone())]
    struct M<T: Clone, const N: usize>([T; N]);
    #[provider]
    struct P<T: Clone, const N: usize>(#[import] M<T, N>)
    where
        T: Eq;

    let p = P(M([String::from("a"), String::from("b")]));
    assert_eq!(
        p.iter::<[String; 2]>().next().unwrap(),
        p.provide::<[String; 2]>()
    );
}

#[test]
fn a_field_export_with_an_associated_type_uses_the_imported_module() {
    trait Source {
        type Item;
    }
    struct Tag;
    impl Source for Tag {
        type Item = i32;
    }
    struct Wrapper<T>(T);
    #[module]
    struct M<T: Source>(#[export] Wrapper<T::Item>);
    #[provider]
    struct P(#[import] M<Tag>);

    let p = P(M(Wrapper(42)));
    assert!(core::ptr::eq(p.provide::<&Wrapper<i32>>(), &p.0.0));
}

#[test]
fn associated_type_made_a_generic_param_should_merge_with_the_type_it_resolves_to() {
    // Given
    trait Source {
        type Item;
    }
    struct Tag;
    impl Source for Tag {
        type Item = i32;
    }
    #[injectable]
    #[module]
    #[export(I, I::from(1u8))]
    struct LiftedModule<T: Source<Item = I>, I: From<u8>>(
        #[inject(core::marker::PhantomData)] core::marker::PhantomData<T>,
    );
    #[injectable]
    #[module]
    #[export(i32, 2)]
    struct ConcreteModule;
    #[injectable]
    #[provider]
    struct Provider(#[import] LiftedModule<Tag, i32>, #[import] ConcreteModule);
    let provider: Provider = init!();
    // When
    let values = provider.iter::<i32>().collect::<Vec<_>>();
    // Then
    assert_eq!(values, vec![1, 2]);
}

#[test]
fn module_exporting_self_and_its_own_name_should_merge_them() {
    mod inner {
        use nject::{injectable, module};

        static OTHER: SelfAndNameModule = SelfAndNameModule(2);

        #[injectable]
        #[module]
        #[export(&'prov Self, self)]
        #[export(&'prov SelfAndNameModule, &OTHER)]
        pub struct SelfAndNameModule(#[inject(1)] pub u8);
    }

    use inner::SelfAndNameModule as RenamedModule;

    #[injectable]
    #[provider]
    struct Provider(#[import] inner::SelfAndNameModule);

    #[injectable]
    #[provider]
    struct RenamedProvider(#[import] RenamedModule);

    let provider: Provider = init!();
    let values = provider
        .iter::<&inner::SelfAndNameModule>()
        .map(|m| m.0)
        .collect::<Vec<_>>();
    assert_eq!(values, vec![1, 2]);
    assert_eq!(provider.provide::<&inner::SelfAndNameModule>().0, 2);

    let renamed: RenamedProvider = init!();
    let renamed_values = renamed
        .iter::<&RenamedModule>()
        .map(|m| m.0)
        .collect::<Vec<_>>();
    assert_eq!(renamed_values, vec![1, 2]);
    assert_eq!(renamed.provide::<&RenamedModule>().0, 2);
}

/// Exports whose types are the same for some generic args (`T` and `u8` when `T = u8`).
#[injectable]
#[module]
#[export(T, self.0.clone())]
#[export(u8, 1)]
#[export(Vec<T>, vec![self.0.clone()])]
#[export(Vec<u8>, vec![2])]
struct OverlappingExportsModule<T: Clone + Default>(#[inject(Default::default())] T);

#[test]
fn generic_module_exports_overlapping_for_some_args_should_be_provided_separately() {
    // Given
    #[injectable]
    #[provider]
    struct Provider(#[import] OverlappingExportsModule<String>);
    let provider: Provider = init!();
    // When
    let value = provider.provide::<String>();
    let byte = provider.provide::<u8>();
    let values = provider.provide::<Vec<String>>();
    let bytes = provider.provide::<Vec<u8>>();
    // Then
    assert_eq!(value, "");
    assert_eq!(byte, 1);
    assert_eq!(values, vec![String::new()]);
    assert_eq!(bytes, vec![2]);
}

#[test]
fn generic_module_exports_of_the_same_type_for_the_imported_args_should_be_merged() {
    // Given
    #[injectable]
    #[provider]
    struct Provider(#[import] OverlappingExportsModule<u8>);
    let provider: Provider = init!();
    // When
    let bytes = provider.iter::<u8>().collect::<Vec<_>>();
    let vecs = provider.iter::<Vec<u8>>().collect::<Vec<_>>();
    // Then
    assert_eq!(bytes, vec![0, 1]);
    assert_eq!(vecs, vec![vec![0], vec![2]]);
    assert_eq!(provider.provide::<u8>(), 1);
    assert_eq!(provider.provide::<Vec<u8>>(), vec![2]);
}

#[test]
fn generic_module_exports_of_the_same_type_for_args_written_with_a_path_should_be_merged() {
    // Given
    #[injectable]
    #[provider]
    // The arg is written in the provider, and the module's `u8` in the module: their paths can't
    // be compared, so the exports are merged by name.
    #[allow(unused_qualifications)]
    struct Provider(#[import] OverlappingExportsModule<core::primitive::u8>);
    let provider: Provider = init!();
    // When
    let bytes = provider.iter::<u8>().collect::<Vec<_>>();
    let vecs = provider.iter::<Vec<u8>>().collect::<Vec<_>>();
    // Then
    assert_eq!(bytes, vec![0, 1]);
    assert_eq!(vecs, vec![vec![0], vec![2]]);
    assert_eq!(provider.provide::<u8>(), 1);
}

#[test]
fn export_factory_borrowing_a_param_of_a_generic_module_should_get_values_from_the_provider() {
    // Given
    struct Wrapper<T>(T);

    #[module]
    #[export(&'prov Self, self)]
    #[export(String, |wrapper: &Wrapper<T>| wrapper.0.to_string())]
    // `Self` uses every param of the module.
    #[export(u32, |module: &Self| module.0.0.into())]
    struct Module<T: std::fmt::Display + Copy + Into<u32>>(#[export] Wrapper<T>);

    #[provider]
    struct Provider(#[import] Module<u8>);
    let provider = Provider(Module(Wrapper(7)));
    // When
    let provided = (provider.provide::<String>(), provider.provide::<u32>());
    let iterated = provider.iter::<String>().collect::<Vec<_>>();
    // Then
    assert_eq!(provided, ("7".to_owned(), 7));
    assert_eq!(iterated, vec!["7"]);
}

#[test]
fn export_factory_with_elided_lifetimes_should_get_values_from_the_provider() {
    // Given
    #[injectable]
    struct Config(#[inject(5)] u16);
    #[injectable]
    struct Wrapper<'a>(&'a Config);
    fn length(value: &str) -> usize {
        value.len()
    }
    #[injectable]
    #[module]
    #[export(String, |config: &Config| config.0.to_string())]
    #[export(u32, |wrapper: Wrapper<'_>| u32::from(wrapper.0.0))]
    // `Wrapper` without `<'_>`: the input's lifetime is elided in a path.
    #[export(u64, |wrapper: Wrapper| u64::from(wrapper.0.0))]
    // `&str` is higher-ranked in `fn(&str)`: the input is the same type as the export.
    #[export(fn(&str) -> usize, length)]
    #[export(usize, |f: fn(&str) -> usize| f("abc"))]
    struct Module {
        #[export]
        config: Config,
    }
    #[injectable]
    #[provider]
    struct Provider(#[import] Module);
    let provider: Provider = init!();
    // When
    let values = (
        provider.provide::<String>(),
        provider.provide::<u32>(),
        provider.provide::<u64>(),
        provider.provide::<usize>(),
    );
    // Then
    assert_eq!(values, ("5".to_owned(), 5, 5, 3));
}

#[test]
fn export_types_with_elided_lifetimes_should_borrow_the_provider() {
    // Given
    struct Wrapper<'a>(&'a u8);
    struct Label<'a>(&'a u8);
    #[module]
    #[export(&str, &self.0)]
    #[export(Wrapper<'_>, Wrapper(&self.1))]
    struct Module(String, #[export(Label<'_>, |x| Label(x))] u8);
    #[provider]
    struct Provider(#[import] Module);
    let provider = Provider(Module(String::from("export"), 1));
    // When
    let values = (
        provider.provide::<&str>(),
        *provider.provide::<Wrapper>().0,
        provider.provide::<Label>().0,
    );
    // Then
    assert_eq!(values, ("export", 1, &1));
}

#[test]
fn more_than_128_struct_exports_and_provides_should_compile_at_the_default_recursion_limit() {
    // Given
    macro_rules! exports_and_provides {
        ($($value:literal)*) => {
            #[injectable]
            #[module]
            $(#[export(usize, $value)])*
            struct Module;
            #[provider]
            $(#[provide([u8; $value], [$value; $value])])*
            struct ManyProvides;
        };
    }
    exports_and_provides!(
        0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33
        34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63
        64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93
        94 95 96 97 98 99 100 101 102 103 104 105 106 107 108 109 110 111 112 113 114 115 116 117
        118 119 120 121 122 123 124 125 126 127 128 129 130 131 132 133 134 135 136 137 138 139 140
        141 142 143 144 145 146 147 148 149
    );
    #[injectable]
    #[provider]
    struct Provider(#[import] Module);
    let provider: Provider = init!();
    // When
    let values = provider.iter::<usize>().collect::<Vec<_>>();
    let last = provider.provide::<usize>();
    let provided = ManyProvides.provide::<[u8; 149]>();
    // Then
    assert_eq!(values, (0..150).collect::<Vec<_>>());
    assert_eq!(last, 149);
    assert_eq!(provided, [149; 149]);
}

#[test]
fn module_with_a_mutable_reference_field_or_imported_by_mutable_reference_should_reborrow_it() {
    // Given
    struct Dep(u8);
    struct State(u8);
    #[module]
    struct DepModule<'a>(#[export] &'a mut Dep);
    #[module]
    #[export(u16, u16::from(self.0.0))]
    struct StateModule(#[export] State);
    #[provider]
    struct Provider<'a>(#[import] DepModule<'a>, #[import] &'a mut StateModule);
    let mut dep = Dep(3);
    let mut state = StateModule(State(5));
    // When
    let values = {
        let provider = Provider(DepModule(&mut dep), &mut state);
        (
            provider.provide::<&Dep>().0,
            provider.provide::<&State>().0,
            provider.provide::<u16>(),
            provider.iter::<u16>().collect::<Vec<_>>(),
        )
    };
    // Then
    assert_eq!(values, (3, 5, 5, vec![5]));
    // The provider's borrows have ended.
    state.0.0 = 7;
    assert_eq!(state.0.0, 7);
}
