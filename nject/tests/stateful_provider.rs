mod common;
pub use common::*;
use nject::{injectable, module, provider};
use std::rc::Rc;

#[provider]
#[provide(&'a StructWithoutDeps, self.lifetime)]
#[provide(Box<dyn Greeter>, |greeter: GreeterOne| Box::new(greeter))]
#[provide(&'prov dyn Greeter, &self.greeter)]
struct Provider<'a> {
    lifetime: &'a StructWithoutDeps,
    #[provide(Rc<i32>, |x| x.clone())]
    shared_rc: Rc<i32>,
    greeter: GreeterTwo,
    #[provide(i32, |x| *x)]
    i32_ref: &'a i32,
}

impl<'a> Provider<'a> {
    fn new() -> Self {
        Self {
            lifetime: &StructWithoutDeps,
            shared_rc: Rc::new(123),
            greeter: GreeterTwo,
            i32_ref: &123,
        }
    }
}

#[test]
fn provide_struct_with_lifetime_deps_should_give_corresponding_struct() {
    // Given
    let provider = Provider::new();
    // When
    let value: StructWithNamedDepAndLifetime = provider.provide();
    // Then
    assert_eq!(
        value,
        StructWithNamedDepAndLifetime {
            dep: &StructWithoutDeps
        }
    );
}

#[test]
fn provide_dyn_trait_with_boxed_dyn_should_give_corresponding_box() {
    // Given
    let provider = Provider::new();
    // When
    let greeter: Box<dyn Greeter> = provider.provide();
    // Then
    assert_eq!(greeter.greet(), GreeterOne.greet());
}

#[test]
fn provide_shared_rc_should_give_same_instance() {
    // Given
    let provider = Provider::new();
    // When
    let shared_one: Rc<i32> = provider.provide();
    let shared_two: Rc<i32> = provider.provide();
    // Then
    assert!(Rc::ptr_eq(&shared_one, &shared_two));
}

#[test]
fn provide_ref_dyn_trait_without_boxing_should_give_corresponding_ref() {
    // Given
    let provider = Provider::new();
    // When
    let greeter: &dyn Greeter = provider.provide();
    // Then
    assert_eq!(greeter.greet(), GreeterTwo.greet());
}

#[test]
fn provide_with_provide_attr_on_field_should_give_corresponding_ref() {
    // Given
    #[provider]
    struct Provider(#[provide] i32);
    let provider = Provider(123);
    // When
    let value: &i32 = provider.provide();
    // Then
    assert_eq!(value, &provider.0);
}

#[test]
fn provide_with_provide_attr_on_ref_field_should_give_corresponding_ref() {
    // Given
    #[provider]
    struct Provider<'a>(#[provide] &'a i32);
    let provider = Provider(&123);
    // When
    let value: &i32 = provider.provide();
    // Then
    assert_eq!(value, provider.0);
}

#[test]
fn provide_with_provide_attr_on_value_field_with_specified_dyn_trait_should_give_corresponding_ref()
{
    // Given
    #[provider]
    struct Provider<T: Greeter>(#[provide(dyn Greeter)] T);
    let provider = Provider(GreeterTwo);
    // When
    let value: &dyn Greeter = provider.provide();
    // Then
    assert_eq!(value.greet(), provider.0.greet());
}

#[test]
fn provide_with_provide_attr_on_ref_field_with_specified_dyn_trait_should_give_corresponding_ref() {
    // Given
    #[provider]
    struct Provider<'a, T: Greeter>(#[provide(dyn Greeter)] &'a T);
    let provider = Provider(&GreeterOne);
    // When
    let value: &dyn Greeter = provider.provide();
    // Then
    assert_eq!(value.greet(), provider.0.greet());
}

#[test]
fn provide_with_provide_attr_on_fields_with_dyn_trait_and_auto_trait_should_give_corresponding_refs()
 {
    // Given
    #[provider]
    struct Provider<'a>(
        #[provide(dyn Greeter + Send)] GreeterOne,
        #[provide(dyn Greeter + Send)] &'a GreeterTwo,
    );
    let provider = Provider(GreeterOne, &GreeterTwo);
    // When
    let greetings = provider
        .iter::<&(dyn Greeter + Send)>()
        .map(|g| g.greet())
        .collect::<Vec<_>>();
    // Then
    assert_eq!(greetings, ["Greeting One", "Greeting Two"]);
}

#[test]
fn provide_with_provide_attr_on_field_with_dyn_trait_and_lifetime_should_give_corresponding_ref() {
    // Given
    struct Borrowed<'a>(&'a str);
    impl Greeter for Borrowed<'_> {
        fn greet(&self) -> String {
            self.0.into()
        }
    }
    #[provider]
    struct Provider<'a>(#[provide(dyn Greeter + 'a)] Borrowed<'a>);
    let provider = Provider(Borrowed("Borrowed"));
    // When
    let value: &dyn Greeter = provider.provide();
    // Then
    assert_eq!(value.greet(), "Borrowed");
}

#[test]
fn provide_with_provide_attr_on_field_with_dyn_trait_from_macro_fragment_should_give_corresponding_ref()
 {
    // Given
    macro_rules! provider_of {
        ($ty:ty) => {
            #[provider]
            struct Provider(#[provide($ty)] GreeterOne);
        };
    }
    provider_of!(dyn Greeter + Send);
    // When
    let value: &(dyn Greeter + Send) = Provider(GreeterOne).provide();
    // Then
    assert_eq!(value.greet(), "Greeting One");
}

#[test]
fn provide_with_value_factory_should_give_corresponding_factory() {
    // Given
    #[injectable]
    #[derive(Debug, PartialEq)]
    struct Dep(#[inject(123)] i32);

    #[provider]
    struct Provider;
    // When
    let provider = Provider.provide::<&dyn nject::Provider<Dep>>();
    // Then
    assert_eq!(provider.provide(), Dep(123));
}

trait Greeter {
    fn greet(&self) -> String;
}

#[injectable]
struct GreeterOne;
impl Greeter for GreeterOne {
    fn greet(&self) -> String {
        "Greeting One".into()
    }
}

#[injectable]
struct GreeterTwo;
impl Greeter for GreeterTwo {
    fn greet(&self) -> String {
        "Greeting Two".into()
    }
}

#[test]
fn provide_with_generic_defaults_should_give_corresponding_values() {
    // Given
    #[injectable]
    struct DefaultFacade<T = i32>(T);

    #[provider]
    #[provide(i32, 123)]
    struct DefaultProvider<T = u8>(T);
    let provider: DefaultProvider = DefaultProvider(1);
    // When
    let facade = provider.provide::<DefaultFacade>();
    // Then
    assert_eq!(facade.0, 123);
    assert_eq!(provider.0, 1u8);
}
// Qualified attributes must also work in a scope with no nject imports.
mod qualified_scope {
    #[test]
    fn scope_accepts_a_qualified_provider_attribute() {
        #[nject::provider]
        #[scope(#[arg] u8)]
        struct P;

        assert_eq!(*P.scope(42).provide::<&u8>(), 42);
    }
}

#[test]
fn provide_factories_borrowing_params_of_a_generic_provider_should_get_values_from_it() {
    // Given
    struct Wrapper<T>(T);
    struct Holder<'a>(&'a u8);
    // `T: 'a` is inferred: an input `Ref<T>`, `Ref<'prov, T>`, requires `T: 'prov`.
    struct Ref<'a, T>(&'a T);

    #[provider]
    #[provide(&'prov Self, self)]
    #[provide(Ref<'prov, T>, Ref(&self.0.0))]
    #[provide(u32, |wrapper: &Wrapper<T>| wrapper.0.into())]
    #[provide(u8, |holder: &Holder<'a>| *holder.0)]
    #[provide(u64, |r: Ref<T>| u64::from(Into::<u32>::into(*r.0)) * 10)]
    // `Self` uses every param of the provider.
    #[provide(u16, |provider: &Self| u16::from(*provider.1.0) * 10)]
    struct Provider<'a, T: Copy + Into<u32>>(#[provide] Wrapper<T>, #[provide] Holder<'a>);
    let byte = 3;
    let provider = Provider(Wrapper(7u16), Holder(&byte));
    // When
    let values = (
        provider.provide::<u32>(),
        provider.provide::<u8>(),
        provider.provide::<u64>(),
        provider.provide::<u16>(),
    );
    // Then
    assert_eq!(values, (7, 3, 70, 30));
}

#[test]
fn provide_factory_taking_self_should_get_the_provider() {
    // Given
    #[provider]
    #[provide(&'prov Self, self)]
    #[provide(u32, |provider: &Self| provider.0 + 1)]
    struct Provider(u32);
    // When
    let value = Provider(7).provide::<u32>();
    // Then
    assert_eq!(value, 8);
}

#[test]
fn generic_provider_with_type_param_named_value_should_provide_and_iterate() {
    use core::marker::PhantomData;
    use nject::module;

    #[module]
    #[export(u8, 42)]
    struct M;

    #[provider]
    struct Provider<Value>(#[import] M, PhantomData<Value>);

    let provider = Provider::<()>(M, PhantomData);
    assert_eq!(provider.provide::<u8>(), 42);
    assert_eq!(provider.iter::<u8>().collect::<Vec<_>>(), vec![42]);
}

#[test]
fn factory_inputs_should_get_a_reference_with_a_provider_lifetime_through_bounds_for_every_borrow()
{
    // Given
    struct Config(u16);
    struct Exported(u16);
    #[injectable]
    struct Port(#[inject(|config: &Config| config.0 + 2)] u16);
    #[injectable]
    #[module]
    #[export(Exported, |config: &Config| Exported(config.0 + 1))]
    struct ExportModule;
    #[provider]
    struct Provider<'a> {
        #[provide]
        config: &'a Config,
        #[import]
        module: ExportModule,
    }
    // The inputs ask for the reference for the borrow: a bound for every borrow accepts them.
    fn values<P>(provider: &P) -> (u16, u16)
    where
        for<'p> P: nject::Provider<'p, Exported> + nject::Provider<'p, Port>,
    {
        let (exported, port): (Exported, Port) = (provider.provide(), provider.provide());
        (exported.0, port.0)
    }
    let config = Config(42);
    let provider = Provider {
        config: &config,
        module: ExportModule,
    };
    // When
    let values = values(&provider);
    // Then
    assert_eq!(values, (43, 44));
}
