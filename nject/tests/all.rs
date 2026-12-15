use nject::{All, Iter, inject, injectable, module, provider};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug, PartialEq)]
struct Total(u32);

#[test]
fn a_provide_factory_should_iterate_the_exports_then_the_provides() {
    // Given
    #[module]
    #[export(u32, 1)]
    #[export(u32, 2)]
    struct Numbers;
    #[provider]
    #[provide(u32, 3)]
    #[provide(Total, |values: All<u32>| Total(values.sum()))]
    #[provide(Vec<u32>, |values: All<u32>| values.collect())]
    struct Provider(#[import] Numbers);
    let provider = Provider(Numbers);
    // When
    let (total, values) = (provider.provide::<Total>(), provider.provide::<Vec<u32>>());
    // Then
    assert_eq!(total, Total(6));
    assert_eq!(values, [1, 2, 3]);
}

#[test]
fn an_all_input_should_be_an_iter_of_the_provider() {
    // Given
    #[provider]
    #[provide(u8, 1)]
    #[provide(u8, 2)]
    #[provide((usize, Vec<u8>), |values: All<u8>| {
        let values: Iter<'_, Provider, u8> = values;
        (values.len(), values.rev().collect())
    })]
    struct Provider;
    // When
    let (len, reversed) = Provider.provide::<(usize, Vec<u8>)>();
    // Then
    assert_eq!((len, reversed), (2, vec![2, 1]));
}

#[test]
fn an_export_factory_should_iterate_what_the_provider_gives() {
    // Given
    #[module]
    #[export(Total, |values: All<u32>| Total(values.sum()))]
    struct TotalModule;
    #[module]
    #[export(u32, 10)]
    struct TenModule;
    #[provider]
    #[provide(u32, 5)]
    struct Provider(#[import] TotalModule, #[import] TenModule);
    // When
    let total = Provider(TotalModule, TenModule).provide::<Total>();
    // Then
    assert_eq!(total, Total(15));
}

#[test]
fn inject_factories_should_iterate_what_the_provider_gives() {
    // Given
    #[inject(|values: All<u32>| Self(values.sum()))]
    struct Injected(u32);
    #[injectable]
    struct Fields {
        #[inject(|values: All<u32>, first: u32| Total(values.sum::<u32>() + first))]
        total: Total,
        injected: Injected,
    }
    #[injectable]
    struct Tuple(#[inject(|values: All<u32>| values.count())] usize);
    #[provider]
    #[provide(u32, 1)]
    #[provide(u32, 2)]
    struct Provider;
    // When
    let (fields, tuple) = (Provider.provide::<Fields>(), Provider.provide::<Tuple>());
    // Then
    assert_eq!((fields.total, fields.injected.0, tuple.0), (Total(5), 3, 2));
}

#[test]
fn all_inputs_should_iterate_references_with_elided_lifetimes() {
    // Given
    trait Greeter {
        fn greet(&self) -> &str;
    }
    struct Hello;
    impl Greeter for Hello {
        fn greet(&self) -> &str {
            "hello"
        }
    }
    struct World;
    impl Greeter for World {
        fn greet(&self) -> &str {
            "world"
        }
    }
    #[provider]
    #[provide(&dyn Greeter, &Hello)]
    #[provide(&dyn Greeter, &World)]
    #[provide(String, |greeters: All<&dyn Greeter>| {
        greeters.map(|g| g.greet()).collect::<Vec<_>>().join(" ")
    })]
    struct Provider;
    // When
    let greeting = Provider.provide::<String>();
    // Then
    assert_eq!(greeting, "hello world");
}

#[test]
fn all_inputs_should_create_the_values_as_they_are_consumed() {
    // Given
    static CREATED: AtomicUsize = AtomicUsize::new(0);
    fn count(value: u32) -> u32 {
        CREATED.fetch_add(1, Ordering::SeqCst);
        value
    }
    #[provider]
    #[provide(u32, count(1))]
    #[provide(u32, count(2))]
    #[provide(u32, count(3))]
    #[provide(Total, |values: All<u32>| Total(values.last().unwrap()))]
    struct Provider;
    // When
    let total = Provider.provide::<Total>();
    // Then
    assert_eq!(total, Total(3));
    assert_eq!(CREATED.load(Ordering::SeqCst), 1);
}

#[test]
fn a_provide_with_an_all_input_should_iterate_the_scope_in_a_scope() {
    // Given
    #[module]
    #[export(u32, 20)]
    struct ScopeModule;
    #[provider]
    #[provide(u32, 1)]
    #[provide(Total, |values: All<u32>| Total(values.sum()))]
    #[scope(#[arg] #[import] ScopeModule)]
    #[scope(#[arg] #[provide(u32, |value| *value)] u32)]
    struct Provider;
    // When
    let (root, scope) = (
        Provider.provide::<Total>(),
        Provider.scope(ScopeModule, 300).provide::<Total>(),
    );
    // Then
    assert_eq!((root, scope), (Total(1), Total(321)));
}

#[test]
fn scope_field_factories_should_iterate_what_the_provider_gives() {
    // Given
    #[provider]
    #[provide(u32, 4)]
    #[provide(u32, 5)]
    #[scope(#[inject(|values: All<u32>| Total(values.sum()))] Total)]
    struct Provider;
    // When
    let scope = Provider.scope();
    // Then
    assert_eq!(scope.provide::<&Total>(), &Total(9));
}

#[test]
fn all_inputs_should_work_with_generic_injectables_modules_and_providers() {
    // Given
    trait Port {
        fn port(&self) -> u16;
    }
    struct Http;
    impl Port for Http {
        fn port(&self) -> u16 {
            80
        }
    }
    #[derive(Debug, PartialEq)]
    struct Collected<T>(Vec<T>);
    #[injectable]
    struct Wrapper<T>(#[inject(|values: All<T>| values.collect())] Vec<T>);
    #[module]
    #[export(Collected<T>, |values: All<T>| Collected(values.collect()))]
    struct CollectModule<T>(std::marker::PhantomData<T>);
    #[provider]
    #[provide(u16, 443)]
    #[provide(Vec<u16>, |ports: All<&'a dyn Port>| ports.map(|p| p.port()).collect())]
    struct Provider<'a, P: Port>(#[provide(dyn Port)] &'a P, #[import] CollectModule<u16>);
    let provider = Provider(&Http, CollectModule(std::marker::PhantomData));
    // When
    let (wrapper, collected, ports) = (
        provider.provide::<Wrapper<u16>>(),
        provider.provide::<Collected<u16>>(),
        provider.provide::<Vec<u16>>(),
    );
    // Then
    assert_eq!(
        (wrapper.0, collected, ports),
        (vec![443], Collected(vec![443]), vec![80])
    );
}

#[test]
fn a_qualified_type_named_all_should_be_an_ordinary_input() {
    // Given
    mod own {
        pub struct All<T>(pub T);
    }
    use own::All as Mine;
    #[provider]
    #[provide(own::All<u8>, own::All(7))]
    #[provide(u16, |value: own::All<u8>| u16::from(value.0))]
    #[provide(u32, |value: Mine<u8>| u32::from(value.0))]
    struct Provider;
    // When
    let (value, renamed) = (Provider.provide::<u16>(), Provider.provide::<u32>());
    // Then
    assert_eq!((value, renamed), (7, 7));
}

#[test]
// The spellings are what this test covers.
#[allow(unused_qualifications, unused_parens)]
fn all_inputs_should_be_recognized_through_macro_fragments_and_parentheses() {
    // Given
    macro_rules! sum_provider {
        ($name:ident, $input:ty) => {
            #[provider]
            #[provide(u8, 1)]
            #[provide(u8, 2)]
            #[provide(Total, |values: $input| Total(values.map(u32::from).sum()))]
            struct $name;
        };
    }
    sum_provider!(Fragment, All<u8>);
    sum_provider!(Qualified, nject::All<u8>);
    #[provider]
    #[provide(u8, 3)]
    #[provide(Total, |values: (All<u8>)| Total(values.map(u32::from).sum()))]
    struct Parenthesized;
    // When
    let totals = (
        Fragment.provide::<Total>(),
        Qualified.provide::<Total>(),
        Parenthesized.provide::<Total>(),
    );
    // Then
    assert_eq!(totals, (Total(3), Total(3), Total(3)));
}
