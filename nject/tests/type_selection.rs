//! Exports and `#[provide]`s are selected by type, not by type name: aliases, associated types,
//! different types with the same name, generic exports, and modules imported through aliases.

#![deny(recursion_depth_exceeding_limit)]

use nject::{init, injectable, module, provider};

/// A chain of injectables, each holding the next one, from `D110` to `u8`.
macro_rules! chain {
    ($first:ident; $($step:ident)*; $last:ident) => {
        chain!(@pairs [$($step)* $last] [$first $($step)*]);
    };
    (@pairs [$($name:ident)*] [$($input:ident)*]) => { $(
        #[injectable] struct $name($input);
        impl From<$name> for u8 {
            fn from(value: $name) -> Self { value.0.into() }
        }
    )* };
}

#[test]
fn dependency_chain_of_a_hundred_and_ten_edges_works_without_a_recursion_warning() {
    chain!(u8;
        D1 D2 D3 D4 D5 D6 D7 D8 D9 D10 D11 D12 D13 D14 D15 D16 D17 D18 D19 D20
        D21 D22 D23 D24 D25 D26 D27 D28 D29 D30 D31 D32 D33 D34 D35 D36 D37 D38 D39 D40
        D41 D42 D43 D44 D45 D46 D47 D48 D49 D50 D51 D52 D53 D54 D55 D56 D57 D58 D59 D60
        D61 D62 D63 D64 D65 D66 D67 D68 D69 D70 D71 D72 D73 D74 D75 D76 D77 D78 D79 D80
        D81 D82 D83 D84 D85 D86 D87 D88 D89 D90 D91 D92 D93 D94 D95 D96 D97 D98 D99 D100
        D101 D102 D103 D104 D105 D106 D107 D108 D109; D110);
    #[provider]
    #[provide(u8, 1)]
    struct P;
    assert_eq!(u8::from(P.provide::<D110>()), 1);
}

#[test]
fn field_created_from_the_fields_before_it_with_a_dependency_chain_of_a_hundred_and_ten_edges_works_without_a_recursion_warning()
 {
    chain!(u8;
        D1 D2 D3 D4 D5 D6 D7 D8 D9 D10 D11 D12 D13 D14 D15 D16 D17 D18 D19 D20
        D21 D22 D23 D24 D25 D26 D27 D28 D29 D30 D31 D32 D33 D34 D35 D36 D37 D38 D39 D40
        D41 D42 D43 D44 D45 D46 D47 D48 D49 D50 D51 D52 D53 D54 D55 D56 D57 D58 D59 D60
        D61 D62 D63 D64 D65 D66 D67 D68 D69 D70 D71 D72 D73 D74 D75 D76 D77 D78 D79 D80
        D81 D82 D83 D84 D85 D86 D87 D88 D89 D90 D91 D92 D93 D94 D95 D96 D97 D98 D99 D100
        D101 D102 D103 D104 D105 D106 D107 D108 D109; D110);
    struct Conn;
    #[provider]
    #[provide(u8, 1)]
    struct P;
    // Created by the temporary provider of `App`: after its source.
    #[injectable]
    #[provider]
    struct App {
        #[provide]
        #[inject(Conn)]
        conn: Conn,
        chain: D110,
    }
    let app: App = P.provide();
    assert_eq!(u8::from(app.chain), 1);
}

#[test]
fn all_factory_input_sites_preserve_hidden_path_lifetimes() {
    #[injectable]
    struct Shared<'a>(&'a u8);
    #[nject::inject(|s: Shared| Self(*s.0))]
    struct OnStruct(u8);
    #[injectable]
    struct OnField(#[inject(|s: Shared| *s.0)] u8);
    #[provider]
    #[provide(u16, |s: Shared| u16::from(*s.0))]
    struct P<T>(#[provide] u8, T);
    let p = P(17, ());
    assert_eq!(
        (
            p.provide::<OnStruct>().0,
            p.provide::<OnField>().0,
            p.provide::<u16>()
        ),
        (17, 17, 17)
    );
}

#[test]
fn borrowed_module_aliases_use_the_actual_module_in_root_and_scope() {
    struct Internal(u8);
    #[module]
    #[export(u8, self.0.0)]
    struct M<T>(#[export] Internal, T);
    type Borrowed<'a, T> = &'a M<T>;
    #[provider]
    #[scope(#[arg] #[import] Borrowed<'scope, u16>)]
    struct P<'a>(#[import] Borrowed<'a, u8>);
    let a = M(Internal(1), 0u8);
    let b = M(Internal(2), 0u16);
    let p = P(&a);
    let s = p.scope(&b);
    assert!(std::ptr::eq(p.provide::<&Internal>(), &a.0));
    assert!(std::ptr::eq(s.provide::<&Internal>(), &b.0));
    assert_eq!(s.provide::<u8>(), 2);
    assert_eq!(s.iter::<u8>().collect::<Vec<_>>(), [1, 2]);
}

#[test]
fn field_export_through_a_mutably_borrowed_module_alias_reborrows_the_field() {
    struct State(u8);
    #[module]
    struct M(#[export] State);
    type Borrowed<'a> = &'a mut M;
    #[provider]
    struct P<'a>(#[import] Borrowed<'a>);
    let mut m = M(State(5));
    let p = P(&mut m);
    assert_eq!(p.provide::<&State>().0, 5);
    m.0.0 = 7;
    assert_eq!(m.0.0, 7);
}

#[test]
fn generic_request_on_concrete_provider_honors_the_selected_source() {
    #[injectable]
    struct Service(#[inject(1)] u8);
    #[provider]
    #[provide(Service, Service(2))]
    struct P;
    fn get<'p, T>(p: &'p P) -> T
    where
        P: nject::Provider<'p, T>,
    {
        p.provide()
    }
    assert_eq!(get::<Service>(&P).0, 2);
}

#[test]
fn generic_provider_supports_multiple_mixed_and_scoped_generic_imports() {
    struct Dep1(u8);
    struct Dep2(u8);

    #[module]
    #[export(u8, 1)]
    struct M1(#[export] Dep1);

    #[injectable]
    #[module]
    #[export(u8, 2)]
    struct M2(
        #[inject(Dep2(20))]
        #[export]
        Dep2,
    );

    #[module]
    #[export(u8, self.0)]
    struct GenericMod<T>(u8, core::marker::PhantomData<T>);

    #[provider]
    struct TwoGen<A, B>(#[import] A, #[import] B);

    #[provider]
    struct MixedGen<A>(#[import] M1, #[import] A);

    #[provider]
    #[scope(#[import] M2)]
    struct GenWithScope<A>(#[import] A);

    #[provider]
    struct GenAndConcreteInst<T>(#[import] GenericMod<T>, #[import] GenericMod<u8>);

    let p1 = TwoGen(M1(Dep1(10)), M2(Dep2(20)));
    assert_eq!(p1.iter::<u8>().collect::<Vec<_>>(), [1, 2]);
    assert_eq!((p1.provide::<&Dep1>().0, p1.provide::<&Dep2>().0), (10, 20));

    let p2 = MixedGen(M1(Dep1(10)), M2(Dep2(20)));
    assert_eq!(p2.iter::<u8>().collect::<Vec<_>>(), [1, 2]);
    assert_eq!((p2.provide::<&Dep1>().0, p2.provide::<&Dep2>().0), (10, 20));

    let p3 = GenWithScope(M1(Dep1(10)));
    let s3 = p3.scope();
    assert_eq!(s3.iter::<u8>().collect::<Vec<_>>(), [1, 2]);
    assert_eq!((s3.provide::<&Dep1>().0, s3.provide::<&Dep2>().0), (10, 20));

    let p4 = GenAndConcreteInst(
        GenericMod::<u16>(7, core::marker::PhantomData),
        GenericMod::<u8>(8, core::marker::PhantomData),
    );
    assert_eq!(p4.iter::<u8>().collect::<Vec<_>>(), [7, 8]);
    assert_eq!(p4.provide::<u8>(), 8);
}

#[test]
fn shared_provide_shortens_outer_lifetime_including_on_invariant_providers_and_scopes() {
    use core::cell::Cell;

    #[injectable]
    struct Service<'a>(&'a str, &'a u8);

    #[provider]
    #[provide(&'static str, "hello")]
    struct StaticAndStack(#[provide] u8);

    #[provider]
    struct InvariantProvider<'a>(
        #[provide] &'a str,
        #[provide] u8,
        #[allow(dead_code)] Cell<&'a ()>,
    );
    fn from_invariant_provider<'a, 'p>(p: &'p InvariantProvider<'a>) -> Service<'p> {
        p.provide()
    }

    #[provider]
    #[scope(#[arg] &'scope str)]
    #[scope(#[arg] u8)]
    #[scope(#[arg] Cell<&'scope ()>)]
    struct InvariantScope;
    fn from_invariant_scope<'s, 'p>(s: &'p InvariantScopeScope<'s>) -> Service<'p> {
        s.provide()
    }

    #[provider]
    struct StackProvide(#[provide] u8);
    fn shorter<'long: 'short, 'short>(p: &'long StackProvide) -> &'short u8 {
        nject::Provider::<'long, &'short u8>::provide(p)
    }

    let p1 = StaticAndStack(42);
    let svc1: Service<'_> = p1.provide();
    assert_eq!((svc1.0, *svc1.1), ("hello", 42));

    let text = String::from("abc");
    let p2 = InvariantProvider(&text, 9, Cell::new(&()));
    let svc2 = from_invariant_provider(&p2);
    assert_eq!((svc2.0, *svc2.1), ("abc", 9));

    let sc = InvariantScope.scope(&text, 11, Cell::new(&()));
    let svc3 = from_invariant_scope(&sc);
    assert_eq!((svc3.0, *svc3.1), ("abc", 11));

    let sp = StackProvide(5);
    assert_eq!(*shorter(&sp), 5);
}

#[test]
fn mutable_reference_fields_reborrow_for_provide_export_and_scope() {
    struct Dep(u8);

    #[module]
    struct M<'a>(#[export] &'a mut Dep);

    #[provider]
    #[scope(#[arg] &'scope mut u32)]
    struct P<'a>(
        #[import] M<'a>,
        #[provide]
        #[provide(u16, |x| u16::from(*x) + 1)]
        &'a mut u8,
    );

    let mut dep = Dep(3);
    let mut byte = 4u8;
    let mut word = 9u32;
    let p = P(M(&mut dep), &mut byte);
    let s = p.scope(&mut word);
    assert_eq!(
        (
            p.provide::<&Dep>().0,
            *p.provide::<&u8>(),
            p.provide::<u16>(),
            *s.provide::<&u32>(),
        ),
        (3, 4, 5, 9)
    );
}

#[test]
fn user_type_parameters_named_nject_provider_do_not_collide() {
    #[injectable]
    struct A<NjectProvider>(NjectProvider);

    #[nject::inject(Self(42, core::marker::PhantomData))]
    struct B<NjectProvider>(u8, core::marker::PhantomData<NjectProvider>);

    #[module]
    #[export(u8, 1)]
    struct M<NjectProvider>(core::marker::PhantomData<NjectProvider>);

    #[provider]
    struct P<NjectProvider>(#[import] M<NjectProvider>);

    let p = P::<u16>(M(core::marker::PhantomData));
    assert_eq!(
        (
            p.provide::<A<u8>>().0,
            p.provide::<B<u16>>().0,
            p.provide::<u8>(),
        ),
        (1, 42, 1)
    );
}

#[test]
fn selection_preserves_user_names_in_its_bounds() {
    struct Njecty(u8);
    #[module]
    #[export(&'prov str, self.0)]
    struct M<'nject_out>(&'nject_out str);
    #[provider]
    #[provide(Njecty, Njecty(3))]
    struct P<NjectModule>(#[import] NjectModule);
    let p = P(M("value"));
    assert_eq!(p.provide::<Njecty>().0, 3);
    assert_eq!(p.iter::<&str>().next(), Some("value"));
}

#[test]
fn shared_exports_with_different_lifetimes_iterate_at_the_common_borrow() {
    trait Name {
        fn name(&self) -> &str;
    }
    impl Name for String {
        fn name(&self) -> &str {
            self
        }
    }
    impl Name for &'static str {
        fn name(&self) -> &str {
            self
        }
    }
    #[module]
    #[export(&'static dyn Name, &"fixed")]
    #[export(&'static str, "fixed")]
    struct Static;
    #[module]
    #[export(&'prov dyn Name, &self.0)]
    #[export(&'prov str, &self.0)]
    struct Owned(String);
    #[provider]
    struct P(#[import] Static, #[import] Owned);
    let p = P(Static, Owned(String::from("borrowed")));
    assert_eq!(p.iter::<&str>().collect::<Vec<_>>(), ["fixed", "borrowed"]);
    assert_eq!(
        p.iter::<&dyn Name>().map(Name::name).collect::<Vec<_>>(),
        ["fixed", "borrowed"]
    );
}

#[test]
fn provider_can_import_its_module_as_a_type_parameter() {
    #[module]
    #[export(u8, 1)]
    #[export(u8, 2)]
    struct M;
    #[provider]
    #[scope(#[arg] u32)]
    struct P<A>(#[import] A);
    let p = P(M);
    let scope = p.scope(0);
    assert_eq!(p.provide::<u8>(), 2);
    assert_eq!(scope.iter::<u8>().collect::<Vec<_>>(), [1, 2]);
}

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
fn bounds_for_every_provider_borrow_should_accept_providers_with_lifetimes() {
    // Given
    use core::marker::PhantomData;
    struct Dep(u8);
    struct Wrapper<T>(T);
    #[injectable]
    struct Facade<'a>(&'a Dep);
    // Factory inputs using a type param of the injectable.
    #[injectable]
    struct Unwrapped<T: Copy>(#[inject(|wrapper: &Wrapper<T>| wrapper.0)] T);
    #[nject::inject(|wrapper: &Wrapper<T>| Self(wrapper.0))]
    struct Injected<T: Copy>(T);
    #[module]
    #[export(&'prov Dep, self.0)]
    #[export(u16, |wrapper: &Wrapper<T>| u16::from(wrapper.0.as_ref()[0]))]
    struct BorrowingModule<'a, T: AsRef<[u8]>>(&'a Dep, PhantomData<T>);
    #[injectable]
    #[module]
    #[export(u32, 9)]
    struct ScopeModule;
    #[provider]
    #[provide(u8, |dep: &Dep, wrapper: &Wrapper<T>| dep.0 + wrapper.0.as_ref()[0])]
    #[scope(#[import] ScopeModule)]
    struct Provider<'a, T: AsRef<[u8]>> {
        #[import]
        module: BorrowingModule<'a, T>,
        #[provide]
        wrapper: Wrapper<T>,
    }
    // Bounds for every borrow (`for<'p>`): the provider and its type args don't have to be
    // `'static`.
    fn values<P, T: Copy + AsRef<[u8]>>(provider: &P) -> (Vec<u16>, Vec<u8>)
    where
        for<'p> P: nject::Provider<'p, &'p Dep>
            + nject::Provider<'p, &'p Wrapper<T>>
            + nject::Provider<'p, u8>
            + nject::Provider<'p, u16>
            + nject::Provider<'p, Facade<'p>>
            + nject::Provider<'p, Unwrapped<T>>
            + nject::Provider<'p, Injected<T>>
            + nject::Iterable<'p, &'p Dep>,
    {
        let dep: &Dep = provider.provide();
        let wrapper: &Wrapper<T> = provider.provide();
        let sum: u8 = provider.provide();
        let exported: u16 = provider.provide();
        let facade: Facade = provider.provide();
        let unwrapped: Unwrapped<T> = provider.provide();
        let injected: Injected<T> = provider.provide();
        let provided = [
            dep.0,
            wrapper.0.as_ref()[0],
            sum,
            facade.0.0,
            unwrapped.0.as_ref()[0],
            injected.0.as_ref()[0],
        ];
        let mut provided = provided.map(u16::from).to_vec();
        provided.push(exported);
        (provided, provider.iter().map(|dep: &Dep| dep.0).collect())
    }
    let dep = Dep(5);
    let bytes = [2u8]; // A local: `T` is `&[u8]` borrowing it.
    let provider = Provider {
        module: BorrowingModule(&dep, PhantomData),
        wrapper: Wrapper(&bytes[..]),
    };
    // When
    let from_provider = values(&provider);
    let from_scope = values(&provider.scope());
    // Then
    let expected = (vec![5, 2, 7, 5, 2, 2, 2], vec![5]);
    assert_eq!(from_provider, expected);
    assert_eq!(from_scope, expected);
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
    assert_eq!(iterated, vec![1, 2]);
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

#[test]
fn module_imported_through_a_type_alias_should_be_provided_and_iterated() {
    // Given
    #[injectable]
    #[module]
    #[export(u8, 1)]
    #[export(u8, 2)]
    struct Module;
    type Alias = Module;
    #[injectable]
    #[provider]
    struct Provider(#[import] Alias);
    let provider = Provider(Module);
    // When
    let provided = provider.provide::<u8>();
    let iterated = provider.iter::<u8>().collect::<Vec<_>>();
    // Then
    assert_eq!(provided, 2);
    assert_eq!(iterated, vec![1, 2]);
}

#[test]
fn generic_module_with_field_exports_imported_through_a_type_alias_should_be_provided() {
    // Given
    #[derive(Debug, PartialEq)]
    struct Dep(u8);
    #[module]
    struct Module<T> {
        #[export]
        dep: Dep,
        _value: T,
    }
    type Alias = Module<String>;
    #[injectable]
    #[provider]
    struct Provider(#[import] Alias);
    let provider = Provider(Module {
        dep: Dep(3),
        _value: String::new(),
    });
    // When
    let dep = provider.provide::<&Dep>();
    // Then
    assert_eq!(dep, &Dep(3));
}

#[test]
fn module_imported_in_a_raw_identifier_field_should_be_provided() {
    // Given
    #[injectable]
    #[module]
    #[export(u8, 1)]
    struct Module;
    #[injectable]
    #[module]
    #[export(u8, 2)]
    struct ScopeModule;
    #[injectable]
    #[provider]
    #[scope(#[import] ScopeModule)]
    struct Provider {
        #[import]
        r#type: Module,
    }
    let provider = Provider { r#type: Module };
    // When
    let value = provider.provide::<u8>();
    let values = provider.scope().iter::<u8>().collect::<Vec<_>>();
    // Then
    assert_eq!(value, 1);
    assert_eq!(values, vec![1, 2]);
}

#[test]
fn generic_provider_importing_a_module_of_an_associated_type_should_provide_its_exports() {
    // Given
    trait Backend {
        type Db;
    }
    struct Postgres;
    impl Backend for Postgres {
        type Db = u8;
    }
    #[injectable]
    #[module]
    #[export(u16, 7)]
    struct Module<D>(#[inject(core::marker::PhantomData)] core::marker::PhantomData<D>);
    #[injectable]
    #[provider]
    #[scope(#[arg] u32)]
    struct Provider<B: Backend>(#[import] Module<B::Db>, core::marker::PhantomData<B>);
    #[injectable]
    #[provider]
    struct WhereProvider<B>(#[import] Module<B::Db>, core::marker::PhantomData<B>)
    where
        B: Backend;
    let provider =
        Provider::<Postgres>(Module(core::marker::PhantomData), core::marker::PhantomData);
    let where_provider =
        WhereProvider::<Postgres>(Module(core::marker::PhantomData), core::marker::PhantomData);
    // When
    let value = provider.provide::<u16>();
    let scoped = provider.scope(1).provide::<u16>();
    let where_value = where_provider.provide::<u16>();
    // Then
    assert_eq!((value, scoped, where_value), (7, 7, 7));
}

#[test]
fn provide_attr_factory_input_with_an_elided_lifetime_in_a_path_should_be_provided() {
    // Given
    #[injectable]
    struct Wrapper<'a>(&'a u8);
    struct Facade(u8);
    // `Wrapper` without `<'_>`: the input's lifetime is elided in a path.
    #[provider]
    #[provide(&'prov u8, &self.0)]
    #[provide(Facade, |wrapper: Wrapper| Facade(*wrapper.0))]
    #[scope(#[arg] u16)]
    struct Provider(u8);
    #[provider]
    #[provide(&'prov u8, self.0)]
    #[provide(Facade, |wrapper: Wrapper| Facade(*wrapper.0))]
    struct Borrowing<'a>(&'a u8);
    let provider = Provider(3);
    let borrowing = Borrowing(&4);
    // When
    let facade = provider.provide::<Facade>();
    let scoped = provider.scope(1).provide::<Facade>();
    let borrowed = borrowing.provide::<Facade>();
    // Then
    assert_eq!((facade.0, scoped.0, borrowed.0), (3, 3, 4));
}

#[test]
fn generic_provider_factory_input_with_a_higher_ranked_lifetime_should_be_provided() {
    // Given
    fn length(value: &str) -> usize {
        value.len()
    }
    struct Length(usize);
    // The factories bound their inputs (generic provider): `&str` stays higher-ranked in
    // `fn(&str)`, as in the `#[provide]`, while `&u8` gets the provider's lifetime.
    #[provider]
    #[provide(fn(&str) -> usize, length)]
    #[provide(&'prov u8, &1)]
    #[provide(Length, |f: fn(&str) -> usize, one: &u8| Length(f("abc") + usize::from(*one)))]
    struct Provider<T>(core::marker::PhantomData<T>);
    let provider = Provider::<u8>(core::marker::PhantomData);
    // When
    let length = provider.provide::<Length>();
    // Then
    assert_eq!(length.0, 4);
}

#[test]
fn provider_importing_more_than_128_modules_should_provide_and_iterate_them() {
    // Given
    macro_rules! modules {
        ($($name:ident = $value:literal),*) => {
            $(
                #[injectable]
                #[module]
                #[export(u16, $value)]
                struct $name;
            )*
            #[injectable]
            #[provider]
            struct Provider($(#[import] $name),*);
            let provider = Provider($($name),*);
            // When
            let provided = provider.provide::<u16>();
            let iterated = provider.iter::<u16>().collect::<Vec<_>>();
            // Then
            assert_eq!(provided, 199);
            assert_eq!(iterated, (0..200).collect::<Vec<u16>>());
        };
    }
    modules!(
        M0 = 0,
        M1 = 1,
        M2 = 2,
        M3 = 3,
        M4 = 4,
        M5 = 5,
        M6 = 6,
        M7 = 7,
        M8 = 8,
        M9 = 9,
        M10 = 10,
        M11 = 11,
        M12 = 12,
        M13 = 13,
        M14 = 14,
        M15 = 15,
        M16 = 16,
        M17 = 17,
        M18 = 18,
        M19 = 19,
        M20 = 20,
        M21 = 21,
        M22 = 22,
        M23 = 23,
        M24 = 24,
        M25 = 25,
        M26 = 26,
        M27 = 27,
        M28 = 28,
        M29 = 29,
        M30 = 30,
        M31 = 31,
        M32 = 32,
        M33 = 33,
        M34 = 34,
        M35 = 35,
        M36 = 36,
        M37 = 37,
        M38 = 38,
        M39 = 39,
        M40 = 40,
        M41 = 41,
        M42 = 42,
        M43 = 43,
        M44 = 44,
        M45 = 45,
        M46 = 46,
        M47 = 47,
        M48 = 48,
        M49 = 49,
        M50 = 50,
        M51 = 51,
        M52 = 52,
        M53 = 53,
        M54 = 54,
        M55 = 55,
        M56 = 56,
        M57 = 57,
        M58 = 58,
        M59 = 59,
        M60 = 60,
        M61 = 61,
        M62 = 62,
        M63 = 63,
        M64 = 64,
        M65 = 65,
        M66 = 66,
        M67 = 67,
        M68 = 68,
        M69 = 69,
        M70 = 70,
        M71 = 71,
        M72 = 72,
        M73 = 73,
        M74 = 74,
        M75 = 75,
        M76 = 76,
        M77 = 77,
        M78 = 78,
        M79 = 79,
        M80 = 80,
        M81 = 81,
        M82 = 82,
        M83 = 83,
        M84 = 84,
        M85 = 85,
        M86 = 86,
        M87 = 87,
        M88 = 88,
        M89 = 89,
        M90 = 90,
        M91 = 91,
        M92 = 92,
        M93 = 93,
        M94 = 94,
        M95 = 95,
        M96 = 96,
        M97 = 97,
        M98 = 98,
        M99 = 99,
        M100 = 100,
        M101 = 101,
        M102 = 102,
        M103 = 103,
        M104 = 104,
        M105 = 105,
        M106 = 106,
        M107 = 107,
        M108 = 108,
        M109 = 109,
        M110 = 110,
        M111 = 111,
        M112 = 112,
        M113 = 113,
        M114 = 114,
        M115 = 115,
        M116 = 116,
        M117 = 117,
        M118 = 118,
        M119 = 119,
        M120 = 120,
        M121 = 121,
        M122 = 122,
        M123 = 123,
        M124 = 124,
        M125 = 125,
        M126 = 126,
        M127 = 127,
        M128 = 128,
        M129 = 129,
        M130 = 130,
        M131 = 131,
        M132 = 132,
        M133 = 133,
        M134 = 134,
        M135 = 135,
        M136 = 136,
        M137 = 137,
        M138 = 138,
        M139 = 139,
        M140 = 140,
        M141 = 141,
        M142 = 142,
        M143 = 143,
        M144 = 144,
        M145 = 145,
        M146 = 146,
        M147 = 147,
        M148 = 148,
        M149 = 149,
        M150 = 150,
        M151 = 151,
        M152 = 152,
        M153 = 153,
        M154 = 154,
        M155 = 155,
        M156 = 156,
        M157 = 157,
        M158 = 158,
        M159 = 159,
        M160 = 160,
        M161 = 161,
        M162 = 162,
        M163 = 163,
        M164 = 164,
        M165 = 165,
        M166 = 166,
        M167 = 167,
        M168 = 168,
        M169 = 169,
        M170 = 170,
        M171 = 171,
        M172 = 172,
        M173 = 173,
        M174 = 174,
        M175 = 175,
        M176 = 176,
        M177 = 177,
        M178 = 178,
        M179 = 179,
        M180 = 180,
        M181 = 181,
        M182 = 182,
        M183 = 183,
        M184 = 184,
        M185 = 185,
        M186 = 186,
        M187 = 187,
        M188 = 188,
        M189 = 189,
        M190 = 190,
        M191 = 191,
        M192 = 192,
        M193 = 193,
        M194 = 194,
        M195 = 195,
        M196 = 196,
        M197 = 197,
        M198 = 198,
        M199 = 199
    );
}

#[test]
fn field_exports_of_foreign_types_generic_params_and_borrowed_fields_are_provided() {
    #[module]
    struct M<'a, T> {
        #[export]
        name: String,
        #[export]
        value: T,
        #[export]
        label: &'a str,
    }
    #[provider]
    struct P<'a>(#[import] M<'a, u32>);

    let p = P(M {
        name: String::from("db"),
        value: 7,
        label: "static",
    });
    assert!(core::ptr::eq(p.provide::<&String>(), &p.0.name));
    assert_eq!(*p.provide::<&u32>(), 7);
    let label: &str = p.provide::<&str>();
    assert_eq!(label, "static");
}

#[test]
fn the_last_export_written_in_the_last_module_exporting_a_type_wins_and_all_are_iterated() {
    struct Dep(u8);
    #[module]
    struct First(#[export] Dep);
    #[module]
    struct Second(#[export] Dep);
    // The struct attributes are written before the fields: the field export comes last.
    #[module]
    #[export(&'prov Dep, &self.1)]
    struct Both(#[export] Dep, Dep);

    #[provider]
    struct LastField(#[import] First, #[import] Second);
    #[provider]
    struct WithBoth(#[import] First, #[import] Both);
    #[provider]
    struct BothFirst(#[import] Both, #[import] First);

    let last_field = LastField(First(Dep(1)), Second(Dep(2)));
    let with_both = WithBoth(First(Dep(1)), Both(Dep(2), Dep(3)));
    let both_first = BothFirst(Both(Dep(2), Dep(3)), First(Dep(1)));
    fn values<'a>(iter: impl Iterator<Item = &'a Dep>) -> Vec<u8> {
        iter.map(|d| d.0).collect()
    }
    assert_eq!(last_field.provide::<&Dep>().0, 2);
    assert_eq!(values(last_field.iter()), [1, 2]);
    assert_eq!(with_both.provide::<&Dep>().0, 2);
    assert_eq!(values(with_both.iter()), [1, 3, 2]);
    assert_eq!(both_first.provide::<&Dep>().0, 1);
    assert_eq!(values(both_first.iter()), [3, 2, 1]);
}

#[test]
fn the_last_provide_attr_written_wins_on_the_provider_and_its_scopes() {
    #[provider]
    #[provide(u8, 1)]
    #[provide(&'prov u16, &self.2)]
    #[scope(#[arg] u32)]
    struct P(#[provide(u8, |x| *x)] u8, #[provide] u16, u16);

    let p = P(2, 3, 4);
    // Field attributes are written after the struct attributes.
    assert_eq!((p.provide::<u8>(), *p.provide::<&u16>()), (2, 3));
    let scope = p.scope(5);
    assert_eq!((scope.provide::<u8>(), *scope.provide::<&u16>()), (2, 3));
}

#[test]
fn provide_attr_wins_over_a_field_export_which_wins_over_an_injectable_type() {
    #[derive(Debug, PartialEq)]
    #[injectable]
    struct Dep(#[inject(1)] u8);
    #[module]
    #[export(Dep, Dep(2))]
    struct Exporting;
    #[module]
    struct Fielded(#[export(Dep, |d| Dep(d.0))] Dep);

    #[provider]
    struct FieldOverInjectable(#[import] Fielded);
    #[provider]
    #[provide(Dep, Dep(4))]
    struct ProvideOverAll(#[import] Exporting, #[import] Fielded);

    assert_eq!(
        FieldOverInjectable(Fielded(Dep(3))).provide::<Dep>(),
        Dep(3)
    );
    assert_eq!(
        ProvideOverAll(Exporting, Fielded(Dep(3))).provide::<Dep>(),
        Dep(4)
    );
}

#[test]
fn elided_lifetimes_in_export_and_provide_types_borrow_the_provider() {
    struct Wrapper<'a>(&'a u8);
    #[module]
    #[export(&str, &self.0)]
    #[export(Wrapper<'_>, Wrapper(&self.1))]
    struct M(String, u8);

    #[provider]
    #[provide(&u16, &self.1)]
    #[provide(Option<&'_ u32>, None)]
    #[provide(fn(&str) -> usize, str::len)]
    #[scope(#[arg] #[provide(Option<&i8>, |x| Some(x))] i8)]
    struct P(#[import] M, u16);

    let p = P(M(String::from("export"), 1), 2);
    let measure = p.provide::<fn(&str) -> usize>();
    assert_eq!(
        (
            p.provide::<&str>(),
            *p.provide::<Wrapper>().0,
            *p.provide::<&u16>(),
            p.provide::<Option<&u32>>(),
            measure("four"),
            p.scope(5).provide::<Option<&i8>>().copied(),
        ),
        ("export", 1, 2, None, 4, Some(5))
    );
}

#[test]
fn generic_imports_of_different_modules_are_allowed() {
    #[module]
    #[export(u8, self.0)]
    struct M<T>(u8, core::marker::PhantomData<T>);
    #[provider]
    struct P<A, B>(#[import] A, #[import] B);

    // The same generic module with other generic args is another module.
    let p = P(
        M::<u8>(1, core::marker::PhantomData),
        M::<u16>(2, core::marker::PhantomData),
    );
    assert_eq!(p.iter::<u8>().collect::<Vec<_>>(), [1, 2]);
}

#[test]
fn generic_providers_whose_sources_ignore_their_parameters_select_without_bounds() {
    use core::marker::PhantomData;

    trait Greeter {
        fn name(&self) -> &'static str;
    }
    struct Dev;
    impl Greeter for Dev {
        fn name(&self) -> &'static str {
            "dev"
        }
    }
    #[injectable]
    struct Dep(#[inject(1)] u8);
    #[injectable]
    struct Facade<'a>(&'a dyn Greeter, Dep);
    #[module]
    #[export(u16, 2)]
    struct Concrete;

    #[provider]
    #[provide(u32, 3)]
    #[scope(#[arg] u64)]
    struct Tagged<T>(#[import] Concrete, PhantomData<T>);
    // The source is a `&'a dyn Greeter`, whatever `T`.
    #[provider]
    struct Erased<'a, T: Greeter>(#[provide(dyn Greeter)] &'a T);

    impl<T> Tagged<T> {
        fn in_impl(&self) -> (u16, u8) {
            (self.provide(), self.provide::<Dep>().0)
        }
    }
    // No `where Tagged<T>: Provider<..>` bounds: nothing selected depends on `T`.
    fn tagged<T>(p: &Tagged<T>) -> (u16, u32, u8, Vec<u16>, u64, u16) {
        let scope = p.scope(4);
        (
            p.provide(),
            p.provide(),
            p.provide::<Dep>().0,
            p.iter::<u16>().collect(),
            *scope.provide::<&u64>(),
            scope.provide(),
        )
    }
    fn erased<T: Greeter>(p: &Erased<'_, T>) -> (&'static str, u8) {
        let facade = p.provide::<Facade>();
        (facade.0.name(), facade.1.0)
    }

    let p = Tagged::<String>(Concrete, PhantomData);
    assert_eq!(tagged(&p), (2, 3, 1, vec![2], 4, 2));
    assert_eq!(p.in_impl(), (2, 1));
    assert_eq!(erased(&Erased(&Dev)), ("dev", 1));
}

#[test]
fn factory_inputs_and_fields_naming_associated_types_should_be_provided() {
    // Given
    trait Message {
        type Handler<'p>;
        type Output;
    }
    struct Created;
    #[injectable]
    struct CreatedHandler(#[inject(7)] u8);
    impl Message for Created {
        type Handler<'p> = CreatedHandler;
        type Output = u16;
    }
    #[injectable]
    struct Field(<Created as Message>::Handler<'static>);
    #[injectable]
    struct Input(#[inject(|handler: <Created as Message>::Handler<'prov>| handler.0)] u8);
    #[nject::inject(|handler: <Created as Message>::Handler<'prov>| Self(handler.0))]
    struct Injected(u8);
    // The second export asks for the first one too.
    #[injectable]
    #[module]
    #[export(u32, |handler: <Created as Message>::Handler<'prov>| u32::from(handler.0))]
    #[export(u32, |first: u32, handler: <Created as Message>::Handler<'prov>| {
        first + u32::from(handler.0)
    })]
    struct Handlers;
    // The second `#[provide]` uses `self`.
    #[provider]
    #[provide(<Created as Message>::Output, |handler: <Created as Message>::Handler<'prov>| {
        u16::from(handler.0)
    })]
    #[provide(u64, |output: <Created as Message>::Output| {
        u64::from(output) + u64::from(self.provide::<u32>())
    })]
    struct Provider(#[import] Handlers);
    let provider = Provider(Handlers);
    // When
    let (field, input, injected) = (
        provider.provide::<Field>().0.0,
        provider.provide::<Input>().0,
        provider.provide::<Injected>().0,
    );
    let exports = provider.iter::<u32>().collect::<Vec<_>>();
    let (output, sum) = (provider.provide::<u16>(), provider.provide::<u64>());
    // Then
    assert_eq!((field, input, injected), (7, 7, 7));
    assert_eq!(exports, vec![7, 14]);
    assert_eq!((output, sum), (7, 21));
}

#[test]
fn fields_after_sources_naming_associated_types_should_be_provided() {
    // Given
    trait Message {
        type Handler<'p>;
    }
    struct Created;
    #[injectable]
    struct CreatedHandler(#[inject(7)] u8);
    impl Message for Created {
        type Handler<'p> = CreatedHandler;
    }
    #[injectable]
    #[module]
    #[export(u16, 1)]
    struct OneModule;
    #[injectable]
    struct Uses(#[inject(|value: u32| value)] u32);
    // The fields after the import are created from the fields before them and the struct's values.
    #[injectable]
    #[provider]
    #[provide(u32, |handler: <Created as Message>::Handler<'prov>, one: u16| {
        u32::from(handler.0) + u32::from(one)
    })]
    struct Holder {
        #[import]
        one: OneModule,
        handler: <Created as Message>::Handler<'static>,
        #[inject(|handler: <Created as Message>::Handler<'prov>| handler.0)]
        value: u8,
        uses: Uses,
    }
    #[provider]
    #[scope(#[import] OneModule)]
    #[scope(<Created as Message>::Handler<'static>)]
    struct Root;
    // When
    let holder = Root.provide::<Holder>();
    let scoped = Root.scope().provide::<&CreatedHandler>().0;
    // Then
    assert_eq!((holder.handler.0, holder.value, holder.uses.0), (7, 7, 8));
    assert_eq!(scoped, 7);
}
