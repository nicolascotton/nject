//! A `#[provide]` body using `self` resolves from its position: for the type it gives, it gets the
//! sources written before it. Typed calls can reach later factories within an ordered section.
//! The rule follows its requests into the injectables and the factory inputs of the sources.

use nject::{Iterable, injectable, module, provider};

#[test]
fn body_bounds_do_not_escape_cfg_or_local_macro_scopes() {
    #[provider]
    #[provide(u8, 12)]
    #[provide(u16, {
        #[cfg(any())]
        let _ = self.provide::<FeatureOnly>();
        #[cfg_attr(all(), cfg(any()))]
        let _ = self.iter::<OtherDisabled>();
        u16::from(self.provide::<u8>())
    })]
    #[provide(String, {
        macro_rules! local_type { () => { u8 }; }
        self.provide::<local_type!()>().to_string()
    })]
    struct Root;
    assert_eq!(Root.provide::<u16>(), 12);
    assert_eq!(Root.provide::<String>(), "12");
}

#[test]
fn typed_forward_references_work_on_either_side_of_an_inferred_call() {
    #[provider]
    #[provide(u8, 5)]
    #[provide(u16, self.provide::<u32>() as u16)]
    #[provide(u32, u32::from(self.provide::<u8>()))]
    #[provide(String, { let n: u16 = self.provide(); n.to_string() })]
    #[provide(usize, self.iter::<u64>().sum::<u64>() as usize)]
    #[provide(u64, self.provide::<String>().parse().unwrap())]
    struct Root;
    assert_eq!(Root.provide::<usize>(), 5);
}

#[test]
fn body_local_types_and_partial_type_inference_stay_inside_the_body() {
    #[provider]
    #[provide(u32, 4)]
    #[provide(String, {type Local = u32; self.provide::<Local>().to_string()})]
    struct Root;
    assert_eq!(Root.provide::<String>(), "4");
}

#[test]
fn typed_body_requests_can_reach_later_bodies_without_eagerly_evaluating_them() {
    #[provider]
    #[provide(String, self.provide::<u32>().to_string())]
    #[provide(u32, self.iter::<u16>().map(u32::from).sum())]
    #[provide(u16, self.provide::<u8>() as u16)]
    #[provide(u8, 42)]
    #[provide(i32, if self.0 { self.provide::<i16>() as i32 } else { 12 })]
    #[provide(i16, unreachable!())]
    struct Root(bool);
    assert_eq!(Root(false).provide::<String>(), "42");
    assert_eq!(Root(false).provide::<i32>(), 12);
}

#[test]
fn scope_only_body_is_available_in_the_scope() {
    #[provider]
    #[scope(#[arg] u32)]
    #[provide(String, self.provide::<&u32>().to_string())]
    struct Root;
    assert_eq!(Root.scope(42).provide::<String>(), "42");
}

#[injectable]
#[module]
#[export(u32, 1)]
struct OneModule;

#[injectable]
struct Doubled(#[inject(|x: u32| x * 2)] u32);

#[injectable]
struct Uses(u32);

// A type naming the scope's lifetime, which the macros can't tell covariant in it.
struct Ref<'a>(&'a u32);

mod items {
    pub fn twice(value: u8) -> u8 {
        value * 2
    }
}

#[test]
fn provide_body_asking_for_its_type_should_get_the_source_before_it() {
    // Given
    #[provider]
    #[provide(u32, self.provide::<u32>() + 10)]
    struct Provider(#[import] OneModule);
    // When
    let value = Provider(OneModule).provide::<u32>();
    // Then
    assert_eq!(value, 11);
}

#[test]
fn provide_bodies_should_wrap_the_provides_of_their_type_written_before_them() {
    // Given
    #[provider]
    #[provide(u32, 1)]
    #[provide(u32, self.provide::<u32>() + 10)]
    #[provide(u32, self.provide::<u32>() * 2)]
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
fn provide_body_asking_for_its_type_without_a_source_before_it_should_inject_it() {
    // Given
    #[injectable]
    struct Count(#[inject(1)] u8);
    #[provider]
    #[provide(Count, Count(self.provide::<Count>().0 + 1))]
    struct Provider;
    // When
    let count = Provider.provide::<Count>();
    // Then
    assert_eq!(count.0, 2);
}

#[test]
fn provide_body_iterating_its_type_should_get_the_sources_before_it() {
    // Given
    #[provider]
    #[provide(u32, 2)]
    #[provide(u32, self.iter::<u32>().sum())]
    #[provide(u32, 4)]
    struct Provider(#[import] OneModule);
    let provider = Provider(OneModule);
    // When
    let values = provider.iter::<u32>().collect::<Vec<_>>();
    // Then
    assert_eq!(values, [1, 2, 3, 4]);
}

#[test]
fn injectable_requested_by_a_provide_body_should_get_the_source_of_its_type_before_it() {
    // Given
    #[provider]
    #[provide(u32, self.provide::<Doubled>().0 + 100)]
    struct Provider(#[import] OneModule);
    let provider = Provider(OneModule);
    // When
    let (value, doubled) = (provider.provide::<u32>(), provider.provide::<Doubled>());
    // Then
    assert_eq!((value, doubled.0), (102, 204));
}

#[test]
fn provide_body_should_reach_the_provide_bodies_written_before_it() {
    // Given
    #[injectable]
    struct Label(#[inject(|x: u64| x.to_string())] String);
    #[provider]
    #[provide(u32, self.provide::<u32>() + 10)]
    // Through iteration.
    #[provide(u64, self.iter::<u32>().map(u64::from).sum())]
    // Through the factory input of an injectable.
    #[provide(String, format!("{}!", self.provide::<Label>().0))]
    struct Provider(#[import] OneModule);
    // When
    let value = Provider(OneModule).provide::<String>();
    // Then
    assert_eq!(value, "12!");
}

#[test]
fn provide_body_should_reach_the_provides_not_using_self_written_after_it() {
    // Given
    #[provider]
    #[provide(String, format!("{}:{}", self.provide::<&str>(), self.provide::<&u8>()))]
    #[provide(&'prov str, "after")]
    struct Provider {
        #[provide]
        value: u8,
    }
    // When
    let value = Provider { value: 3 }.provide::<String>();
    // Then
    assert_eq!(value, "after:3");
}

#[test]
#[allow(unused_qualifications)] // `self::` is a path, not the provider.
fn provide_body_should_get_the_provider_fields_methods_and_type() {
    // Given
    #[derive(Clone, Debug, PartialEq)]
    #[provider]
    #[provide(&'prov Self, self)]
    #[provide(Option<&'prov Self>, Some(self))]
    #[provide(Provider, Self::clone(self))]
    #[provide(u8, self::items::twice(self.0) + self.offset())]
    #[provide(u16, u16::from(self.provide::<u8>()) + u16::from(self.0))]
    struct Provider(u8);
    impl Provider {
        fn offset(&self) -> u8 {
            1
        }
    }
    let provider = Provider(5);
    // When
    let (provided, cloned, value) = (
        provider.provide::<&Provider>(),
        provider.provide::<Provider>(),
        provider.provide::<u16>(),
    );
    // Then
    assert!(std::ptr::eq(provided, &provider));
    assert!(std::ptr::eq(
        provider.provide::<Option<&Provider>>().unwrap(),
        &provider
    ));
    assert_eq!((cloned, value), (Provider(5), 16));
}

#[test]
fn provide_body_passing_self_to_generic_code_should_resolve_from_its_position() {
    // Given
    fn sum<'p>(provider: &'p impl Iterable<'p, u32>) -> u32 {
        provider.iter().sum()
    }
    #[provider]
    #[provide(u32, 2)]
    #[provide(u32, sum(self) * 10)]
    struct Provider(#[import] OneModule);
    // When
    let value = Provider(OneModule).provide::<u32>();
    // Then
    assert_eq!(value, 30);
}

#[test]
fn export_requested_by_a_provide_body_should_get_its_inputs_from_the_position_of_the_body() {
    // Given
    #[injectable]
    #[module]
    #[export(u16, |x: u32| x as u16 + 1)]
    struct PlusOneModule;
    #[provider]
    #[provide(u32, u32::from(self.provide::<u16>()) * 10)]
    struct Provider(#[import] OneModule, #[import] PlusOneModule);
    let provider = Provider(OneModule, PlusOneModule);
    // When
    let (value, exported) = (provider.provide::<u32>(), provider.provide::<u16>());
    // Then
    assert_eq!((value, exported), (20, 21));
}

#[test]
fn struct_created_by_a_provide_body_should_get_the_sources_of_its_fields_from_the_body() {
    // Given
    #[injectable]
    #[module]
    #[export(u8, 7)]
    struct SevenModule;
    #[injectable]
    #[provider]
    struct Holder {
        #[import]
        seven: SevenModule,
        uses: Uses,
    }
    #[provider]
    #[provide(u32, self.provide::<Holder>().uses.0 + 100)]
    struct Provider(#[import] OneModule);
    // When
    let value = Provider(OneModule).provide::<u32>();
    // Then
    assert_eq!(value, 101);
}

#[test]
fn struct_created_by_a_provide_body_should_get_a_long_reference_for_the_borrow() {
    // Given
    struct Config(u32);
    #[injectable]
    struct ConfigValue(#[inject(|config: &Config, x: u32| config.0 + x)] u32);
    #[injectable]
    #[module]
    #[export(u8, 7)]
    struct SevenModule;
    #[injectable]
    #[provider]
    struct Holder {
        #[import]
        seven: SevenModule,
        value: ConfigValue,
    }
    #[provider]
    #[provide(&'a Config, self.config)]
    #[provide(u32, self.provide::<Holder>().value.0 + 100)]
    struct Provider<'a> {
        #[import]
        one: OneModule,
        config: &'a Config,
    }
    let config = Config(41);
    // When
    let value = Provider {
        one: OneModule,
        config: &config,
    }
    .provide::<u32>();
    // Then
    assert_eq!(value, 142);
}

#[test]
fn provide_body_in_a_scope_should_resolve_from_its_position_in_the_scope() {
    // Given
    #[injectable]
    #[module]
    #[export(u32, 10)]
    struct TenModule;
    #[injectable]
    #[provider]
    #[provide(u32, self.provide::<u32>() + 1)]
    #[scope(#[import] TenModule)]
    struct Provider(#[import] OneModule);
    let provider = Provider(OneModule);
    // When
    let scope = provider.scope();
    // Then
    assert_eq!((provider.provide::<u32>(), scope.provide::<u32>()), (2, 11));
    assert_eq!(scope.iter::<u32>().collect::<Vec<_>>(), [1, 10, 11]);
}

#[test]
fn provide_body_in_a_scope_injecting_itself_should_give_the_scope_to_what_it_requests() {
    // Given
    #[injectable]
    struct Handler(#[inject(|s: &'prov ProviderScope<'prov>| *s.provide::<&Ref>().0)] u32);
    #[injectable]
    #[module]
    #[export(String, |h: Handler| format!("scoped {}", h.0))]
    struct ScopeModule;
    #[injectable]
    #[module]
    #[export(String, String::from("root"))]
    struct RootModule;
    // A scope with a field that the macros can't tell covariant in `'scope` only injects itself.
    #[provider]
    #[provide(usize, self.provide::<String>().len())]
    #[scope(#[import] ScopeModule)]
    #[scope(#[arg] Ref<'scope>)]
    struct Provider(#[import] RootModule);
    let provider = Provider(RootModule);
    // When
    let (value, scoped) = (
        provider.provide::<usize>(),
        provider.scope(Ref(&7)).provide::<usize>(),
    );
    // Then
    assert_eq!((value, scoped), (4, 8));
}

#[test]
fn struct_created_by_a_provide_body_in_a_scope_injecting_itself_should_get_the_scope_for_its_fields()
 {
    // Given
    // A field with lifetimes, injected with the provider creating its struct: the scope.
    #[injectable]
    struct Handler<'a>(
        #[inject(|s: &'prov ProviderScope<'prov>| *s.provide::<&Ref>().0)] u32,
        #[inject(std::marker::PhantomData)] std::marker::PhantomData<&'a ()>,
    );
    #[injectable]
    #[provider]
    struct Holder<'a> {
        #[import]
        one: OneModule,
        handler: Handler<'a>,
    }
    #[injectable]
    #[module]
    #[export(String, |h: Holder<'prov>| format!("scoped {}", h.handler.0))]
    struct ScopeModule;
    #[injectable]
    #[module]
    #[export(String, String::from("root"))]
    struct RootModule;
    #[provider]
    #[provide(usize, self.provide::<String>().len())]
    #[scope(#[import] ScopeModule)]
    #[scope(#[arg] Ref<'scope>)]
    struct Provider(#[import] RootModule);
    let provider = Provider(RootModule);
    // When
    let scoped = provider.scope(Ref(&12345)).provide::<usize>();
    // Then
    assert_eq!(scoped, 12);
}

#[test]
fn provide_body_in_a_scope_shortening_its_lifetime_should_give_the_scope_to_what_it_requests() {
    // Given
    #[injectable]
    struct Handler(#[inject(|s: &'prov ProviderScope<'prov>| *s.provide::<&u32>())] u32);
    #[injectable]
    #[module]
    #[export(String, |h: Handler| format!("scoped {}", h.0))]
    struct ScopeModule;
    #[injectable]
    #[module]
    #[export(String, String::from("root"))]
    struct RootModule;
    #[provider]
    #[provide(usize, self.provide::<String>().len())]
    #[scope(#[import] ScopeModule)]
    #[scope(#[arg] #[provide(&'prov u32, |v| v)] u32)]
    struct Provider(#[import] RootModule);
    let provider = Provider(RootModule);
    // When
    let scoped = provider.scope(7).provide::<usize>();
    // Then
    assert_eq!(scoped, 8);
}

#[test]
fn provide_body_should_reach_a_long_reference_given_by_a_provide_body_before_it_for_the_borrow() {
    // Given
    struct Config(u32);
    #[injectable]
    struct ConfigValue(#[inject(|config: &Config| config.0)] u32);
    #[injectable]
    #[provider]
    struct Holder {
        #[import]
        one: OneModule,
        value: ConfigValue,
    }
    #[provider]
    #[provide(&'a Config, self.config())]
    #[provide(u32, self.provide::<Holder>().value.0 + 1)]
    struct Provider<'a>(&'a Config);
    impl<'a> Provider<'a> {
        fn config(&self) -> &'a Config {
            self.0
        }
    }
    let config = Config(41);
    // When
    let value = Provider(&config).provide::<u32>();
    // Then
    assert_eq!(value, 42);
}

#[test]
fn provide_body_should_format_self_as_the_provider() {
    // Given
    #[derive(Debug)]
    #[provider]
    #[provide(String, format!("{self:?} {:?} {}", self, self))]
    struct Provider(u8);
    impl std::fmt::Display for Provider {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "provider {}", self.0)
        }
    }
    // When
    let value = Provider(1).provide::<String>();
    // Then
    assert_eq!(value, "Provider(1) Provider(1) provider 1");
}

#[test]
fn provide_body_should_call_provide_and_iter_on_self_with_any_type_argument() {
    // Given
    #[provider]
    #[provide(u8, 2)]
    #[provide(Box<dyn Fn() -> u8>, Box::new(|| 3))]
    #[provide(Vec<Vec<u8>>, vec![vec![self.provide::<u8>()]])]
    #[provide(u32, u32::from(self.provide::<Box<dyn Fn() -> u8>>()()) + u32::from(self.provide::<Vec<Vec<u8>>>()[0][0]))]
    #[provide(u64, { let x: u8 = self.provide(); u64::from(x) + self.iter::<u8>().map(u64::from).sum::<u64>() })]
    struct Provider;
    // When
    let values = (Provider.provide::<u32>(), Provider.provide::<u64>());
    // Then
    assert_eq!(values, (5, 4));
}

#[test]
fn provide_body_should_get_the_provider_as_its_type_with_self_as_self() {
    // Given
    trait Named {
        fn name(&self) -> String;
    }
    #[derive(Clone)]
    #[provider]
    #[provide(&'prov dyn Named, self as &Self)]
    #[provide(u64, { let Self(a, b) = self as &Self; u64::from(a + b) })]
    #[provide(u32, match self as &Self { Self(a, _) => *a })]
    #[provide(Provider, Self { 0: 9, ..*(self as &Self) })]
    struct Provider(u32, u32);
    impl Named for Provider {
        fn name(&self) -> String {
            format!("provider {}", self.0)
        }
    }
    let provider = Provider(1, 2);
    // When
    let (name, sum, first, updated) = (
        provider.provide::<&dyn Named>().name(),
        provider.provide::<u64>(),
        provider.provide::<u32>(),
        provider.provide::<Provider>(),
    );
    // Then
    assert_eq!(
        (name.as_str(), sum, first, updated.0, updated.1),
        ("provider 1", 3, 1, 9, 2)
    );
}
