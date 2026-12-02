//! With the `type-id-iteration` feature, exports are merged by type, not by type name: the
//! limitations of the merge by name are lifted.
#![cfg(feature = "type-id-iteration")]
#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]

use nject::{init, injectable, module, provider};

#[test]
fn exports_of_different_types_with_the_same_name_should_be_provided_and_iterated_separately() {
    // Given
    mod db {
        pub struct Config(pub &'static str);

        #[nject::injectable]
        #[nject::module]
        #[export(Config, Config("db"))]
        pub struct DbModule;
    }
    mod http {
        pub struct Config(pub &'static str);

        #[nject::injectable]
        #[nject::module]
        #[export(Config, Config("http"))]
        pub struct HttpModule;
    }
    #[injectable]
    #[provider]
    struct Provider(#[import] db::DbModule, #[import] http::HttpModule);
    let provider: Provider = init!();
    // When
    let db = provider.provide::<db::Config>();
    let http = provider.provide::<http::Config>();
    let dbs = provider
        .iter::<db::Config>()
        .map(|c| c.0)
        .collect::<Vec<_>>();
    // Then
    assert_eq!((db.0, http.0), ("db", "http"));
    assert_eq!(dbs, vec!["db"]);
}

#[test]
fn exports_of_a_type_and_its_alias_should_be_merged() {
    // Given
    pub struct Handler(u8);
    pub type MyHandler = Handler;
    #[injectable]
    #[module]
    #[export(Handler, Handler(1))]
    struct HandlerModule;
    #[injectable]
    #[module]
    #[export(MyHandler, Handler(2))]
    struct AliasModule;
    #[injectable]
    #[provider]
    struct Provider(#[import] HandlerModule, #[import] AliasModule);
    let provider: Provider = init!();
    // When
    let values = provider.iter::<Handler>().map(|h| h.0).collect::<Vec<_>>();
    let last = provider.provide::<MyHandler>();
    // Then
    assert_eq!(values, vec![1, 2]);
    assert_eq!(last.0, 2);
}

#[test]
fn exports_of_an_associated_type_should_be_merged_with_the_type_it_resolves_to() {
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
    #[export(T::Item, 1)]
    struct LiftedModule<T: Source<Item = i32>>(
        #[inject(core::marker::PhantomData)] core::marker::PhantomData<T>,
    );
    #[injectable]
    #[module]
    #[export(i32, 2)]
    struct ConcreteModule;
    #[injectable]
    #[provider]
    struct Provider(#[import] LiftedModule<Tag>, #[import] ConcreteModule);
    let provider: Provider = init!();
    // When
    let values = provider.iter::<i32>().collect::<Vec<_>>();
    let last = provider.provide::<i32>();
    // Then
    assert_eq!(values, vec![1, 2]);
    assert_eq!(last, 2);
}

#[test]
fn exports_of_a_type_with_other_lifetimes_should_provide_the_last_one() {
    // Given
    #[injectable]
    #[module]
    #[export(&'static str, "static")]
    struct StaticModule;
    #[injectable]
    #[module]
    #[export(&'prov str, "prov")]
    struct ProvModule;
    #[injectable]
    #[provider]
    struct Provider(#[import] StaticModule, #[import] ProvModule);
    let provider: Provider = init!();
    // When
    let value = provider.provide::<&str>();
    // Then
    assert_eq!(value, "prov");
}

#[test]
fn generic_provider_importing_a_generic_module_should_provide_its_generic_exports() {
    // Given
    #[injectable]
    #[module]
    #[export(T, self.0.clone())]
    #[export(Vec<T>, vec![self.0.clone()])]
    #[export(Vec<u8>, vec![0])]
    struct GenericModule<T: Clone>(T);
    #[provider]
    struct Provider<T: Clone>(#[import] GenericModule<T>);
    let provider = Provider(GenericModule(7u8));
    // When
    let value = provider.provide::<u8>();
    // `Vec<T>` and `Vec<u8>` are the same type: the last one is provided, both are iterated.
    let last = provider.provide::<Vec<u8>>();
    let values = provider.iter::<Vec<u8>>().collect::<Vec<_>>();
    // Then
    assert_eq!(value, 7);
    assert_eq!(last, vec![0]);
    assert_eq!(values, vec![vec![7], vec![0]]);
}

#[test]
fn exported_injectable_type_should_be_provided_from_the_export() {
    // Given
    #[injectable]
    struct Dep(#[inject(1)] u8);
    #[injectable]
    #[module]
    #[export(Dep, Dep(2))]
    struct DepModule;
    #[injectable]
    #[provider]
    struct Provider(#[import] DepModule);
    let provider: Provider = init!();
    // When
    let dep = provider.provide::<Dep>();
    // Then
    assert_eq!(dep.0, 2);
}

#[test]
fn dyn_provider_should_be_provided() {
    // Given
    #[injectable]
    #[module]
    #[export(u8, 3)]
    struct ByteModule;
    #[injectable]
    #[provider]
    struct Provider(#[import] ByteModule);
    let provider: Provider = init!();
    // When
    let dyn_provider = provider.provide::<&dyn nject::Provider<u8>>();
    // Then
    assert_eq!(dyn_provider.provide(), 3);
}

#[test]
fn provider_with_more_than_128_exports_should_provide_and_iterate_them() {
    // Given
    macro_rules! module {
        ($name:ident, $($value:literal)*) => {
            #[injectable]
            #[module]
            $(#[export(u16, $value)])*
            #[export(u8, 1)]
            struct $name;
        };
    }
    module!(FirstModule, 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95 96 97 98 99);
    module!(SecondModule, 100 101 102 103 104 105 106 107 108 109 110 111 112 113 114 115 116 117 118 119 120 121 122 123 124 125 126 127 128 129 130 131 132 133 134 135 136 137 138 139 140 141 142 143 144 145 146 147 148 149 150 151 152 153 154 155 156 157 158 159);
    #[injectable]
    #[provider]
    struct Provider(#[import] FirstModule, #[import] SecondModule);
    let provider: Provider = init!();
    // When
    let last = provider.provide::<u16>();
    let values = provider.iter::<u16>().collect::<Vec<_>>();
    let byte = provider.provide::<u8>();
    // Then
    assert_eq!(last, 159);
    assert_eq!(values, (0..160).collect::<Vec<_>>());
    assert_eq!(byte, 1);
}

#[test]
fn provider_with_lifetimes_related_by_its_fields_should_compile() {
    // Given
    #[module]
    #[export(u16, *self.0)]
    struct BorrowingModule<'a>(&'a u16);
    // `'a: 'b` is implied by the field, not written.
    #[provider]
    struct Provider<'a, 'b>(#[import] &'b BorrowingModule<'a>);
    let value = 5;
    let module = BorrowingModule(&value);
    let provider = Provider(&module);
    // When
    let provided = provider.provide::<u16>();
    let iterated = provider.iter::<u16>().collect::<Vec<_>>();
    // Then
    assert_eq!(provided, 5);
    assert_eq!(iterated, vec![5]);
}

#[test]
fn scope_of_a_provider_with_lifetimes_and_type_params_should_provide_and_iterate() {
    // Given
    #[module]
    #[export(u16, *self.0)]
    struct BorrowingModule<'a>(&'a u16);
    #[injectable]
    #[module]
    #[export(u16, 9)]
    struct ScopeModule;
    #[provider]
    #[scope(#[import] ScopeModule)]
    struct Provider<'a, T: 'static>(
        #[import] BorrowingModule<'a>,
        #[provide] core::marker::PhantomData<T>,
    );
    let value = 5;
    let provider = Provider::<u8>(BorrowingModule(&value), core::marker::PhantomData);
    let scope = provider.scope();
    // When
    let provided = scope.provide::<u16>();
    let iterated = scope.iter::<u16>().collect::<Vec<_>>();
    // Then
    assert_eq!(provided, 9);
    assert_eq!(iterated, vec![5, 9]);
}

#[test]
fn provide_attr_should_win_over_an_export_of_the_same_type() {
    // Given
    #[injectable]
    #[module]
    #[export(u8, 1)]
    struct Module;
    #[injectable]
    #[provider]
    #[provide(u8, 2)]
    struct Provider(#[import] Module);
    let provider: Provider = init!();
    // When
    let provided = provider.provide::<u8>();
    let iterated = provider.iter::<u8>().collect::<Vec<_>>();
    // Then
    assert_eq!(provided, 2);
    assert_eq!(iterated, vec![1]);
}

#[test]
fn provide_attr_should_win_over_an_injectable_type() {
    // Given
    #[injectable]
    #[derive(Debug, PartialEq)]
    struct Value(#[inject(1)] u8);
    #[provider]
    #[provide(Value, Value(2))]
    struct Provider;
    // When
    let provided = Provider.provide::<Value>();
    // Then
    assert_eq!(provided, Value(2));
}

#[test]
fn last_provide_attr_of_a_type_should_win() {
    // Given
    #[provider]
    #[provide(u8, 1)]
    #[provide(u8, 2)]
    struct Provider;
    // When
    let provided = Provider.provide::<u8>();
    // Then
    assert_eq!(provided, 2);
}

#[test]
fn generic_field_should_be_provided_as_is() {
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
    #[injectable]
    #[module]
    #[export(u8, 3)]
    struct Module;
    #[provider]
    struct Provider<T>(#[provide] T, #[import] Module);
    let provider = Provider(Hello, Module);
    // When
    let greeter = provider.provide::<&Hello>();
    let exported = provider.provide::<u8>();
    let numbers = Provider(7u8, Module);
    // Then
    assert_eq!(greeter.greet(), "hello");
    assert_eq!(exported, 3);
    assert_eq!(*numbers.provide::<&u8>(), 7);
    assert_eq!(numbers.provide::<u8>(), 3);
}

#[test]
fn scope_field_should_win_over_its_provider_provide_attr() {
    // Given
    #[derive(Debug, PartialEq)]
    struct Value(u8);
    #[provider]
    #[provide(u8, 1)]
    #[scope(#[arg] u8)]
    struct Provider(#[provide] Value);
    let provider = Provider(Value(5));
    let scope = provider.scope(2);
    // When
    let from_provider = provider.provide::<u8>();
    let from_scope = scope.provide::<&u8>();
    let value = scope.provide::<&Value>();
    let scope_itself = scope.provide::<&ProviderScope>();
    // Then
    assert_eq!(from_provider, 1);
    assert_eq!(*from_scope, 2);
    assert_eq!(value, &Value(5));
    assert_eq!(*scope_itself.provide::<&u8>(), 2);
}

#[test]
fn generic_provider_with_generic_provide_attr_should_use_factories_and_scopes() {
    // Given
    #[injectable]
    struct Dep;
    struct Built(u8);
    #[provider]
    #[provide(Built, |dep: Dep| { let _ = dep; Built(4) })]
    #[scope(Dep)]
    struct Provider<T>(#[provide] core::marker::PhantomData<T>);
    let provider = Provider::<u8>(core::marker::PhantomData);
    // When
    let built = provider.provide::<Built>();
    let scope = provider.scope();
    let _: &Dep = scope.provide();
    let _: &core::marker::PhantomData<u8> = scope.provide();
    // Then
    assert_eq!(built.0, 4);
}
