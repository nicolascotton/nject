use nject::{inject, injectable, provider};
mod common;
pub use common::*;

#[provider]
struct Provider;

#[test]
fn provide_struct_without_deps_should_give_corresponding_struct() {
    // Given
    let provider = Provider {};
    // When
    let value: StructWithoutDeps = provider.provide();
    // Then
    assert_eq!(value, StructWithoutDeps {});
}

#[test]
fn provide_struct_with_named_deps_should_give_corresponding_struct() {
    // Given
    let provider = Provider {};
    // When
    let value: StructWithNamedDeps = provider.provide();
    // Then
    assert_eq!(
        value,
        StructWithNamedDeps {
            dep: StructWithoutDeps {}
        }
    );
}

#[test]
fn provide_struct_with_unnamed_deps_should_give_corresponding_struct() {
    // Given
    let provider = Provider {};
    // When
    let value: StructWithUnnamedDeps = provider.provide();
    // Then
    assert_eq!(value, StructWithUnnamedDeps(StructWithoutDeps));
}

#[test]
fn provide_struct_with_named_generic_deps_should_give_corresponding_struct() {
    // Given
    let provider = Provider {};
    // When
    let value: StructWithNamedGenericDeps<StructWithoutDeps> = provider.provide();
    // Then
    assert_eq!(
        value,
        StructWithNamedGenericDeps {
            dep: StructWithoutDeps
        }
    );
}

#[test]
fn provide_struct_with_unnamed_generic_deps_should_give_corresponding_struct() {
    // Given
    let provider = Provider {};
    // When
    let value: StructWithUnnamedGenericDeps<StructWithoutDeps> = provider.provide();
    // Then
    assert_eq!(value, StructWithUnnamedGenericDeps(StructWithoutDeps));
}

#[test]
fn provide_struct_with_non_injectable_named_deps_with_inject_annotation_should_give_corresponding_struct()
 {
    // Given
    let provider = Provider {};
    // When
    let value: StructWithNonInjectableNamedDeps = provider.provide();
    // Then
    assert_eq!(
        value,
        StructWithNonInjectableNamedDeps {
            dep: NonInjectableStruct { value: 123 }
        }
    );
}

#[test]
fn provide_struct_with_non_injectable_named_deps_and_inject_annotation_should_prioritize_annotation_on_struct()
 {
    // Given
    let provider = Provider {};
    // When
    let value: StructWithNonInjectableNamedDepsAndInjectAttr = provider.provide();
    // Then
    assert_eq!(
        value,
        StructWithNonInjectableNamedDepsAndInjectAttr {
            non_inj_dep: NonInjectableStruct { value: 456 },
            dep: StructWithoutDeps
        }
    );
}

#[test]
fn provide_struct_with_non_injectable_unnamed_deps_with_inject_annotation_should_give_corresponding_struct()
 {
    // Given
    let provider = Provider {};
    // When
    let value: StructWithNonInjectableUnnamedDeps = provider.provide();
    // Then
    assert_eq!(
        value,
        StructWithNonInjectableUnnamedDeps(NonInjectableStruct { value: 123 })
    );
}

#[test]
fn provide_struct_with_non_injectable_unnnamed_deps_and_inject_annotation_should_prioritize_annotation_on_struct()
 {
    // Given
    let provider = Provider {};
    // When
    let value: StructWithNonInjectableUnnamedDepsAndInjectAttr = provider.provide();
    // Then
    assert_eq!(
        value,
        StructWithNonInjectableUnnamedDepsAndInjectAttr(
            NonInjectableStruct { value: 456 },
            StructWithoutDeps
        )
    );
}

#[test]
fn provide_struct_with_inject_factory_and_additionnal_injectable_inputs_should_give_corresponding_struct()
 {
    // Given
    let provider = Provider {};
    // When
    let value: PartiallyInjectableStruct = provider.provide();
    // Then
    assert_eq!(
        value,
        PartiallyInjectableStruct {
            value: 123,
            injectable_dep: StructWithoutDeps
        }
    );
}

#[test]
fn provide_struct_with_inject_factory_and_additionnal_injectable_inputs_on_field_should_give_corresponding_struct()
 {
    // Given
    let provider = Provider {};
    // When
    let value: StructWithPartiallyInjectableDepAndInjectAttr = provider.provide();
    // Then
    assert_eq!(
        value,
        StructWithPartiallyInjectableDepAndInjectAttr(PartiallyInjectableStruct {
            value: 111,
            injectable_dep: StructWithoutDeps
        })
    );
}

#[injectable]
#[derive(Debug, PartialEq)]
struct StructWithNonInjectableNamedDeps {
    dep: NonInjectableStruct,
}

#[inject(Self { value: 123 })]
#[derive(Debug, PartialEq)]
struct NonInjectableStruct {
    value: i32,
}

#[inject(|dep: StructWithoutDeps| Self { value: 123, injectable_dep: dep })]
#[derive(Debug, PartialEq)]
struct PartiallyInjectableStruct {
    value: i32,
    injectable_dep: StructWithoutDeps,
}

#[injectable]
#[derive(Debug, PartialEq)]
struct StructWithNonInjectableNamedDepsAndInjectAttr {
    #[inject(NonInjectableStruct { value: 456 })]
    non_inj_dep: NonInjectableStruct,
    dep: StructWithoutDeps,
}

#[injectable]
#[derive(Debug, PartialEq)]
struct StructWithNonInjectableUnnamedDeps(NonInjectableStruct);

#[injectable]
#[derive(Debug, PartialEq)]
struct StructWithNonInjectableUnnamedDepsAndInjectAttr(
    #[inject( NonInjectableStruct { value: 456 })] NonInjectableStruct,
    StructWithoutDeps,
);

#[injectable]
#[derive(Debug, PartialEq)]
struct StructWithPartiallyInjectableDepAndInjectAttr(
    #[inject(|injectable_dep: StructWithoutDeps| PartiallyInjectableStruct { value: 111, injectable_dep })]
     PartiallyInjectableStruct,
);

#[test]
fn provide_enum_with_inject_attr_should_provide_the_injected_value() {
    // Given
    #[derive(Debug, PartialEq)]
    #[nject::inject(Mode::Safe)]
    enum Mode {
        #[allow(dead_code)]
        Fast,
        Safe,
    }
    #[provider]
    struct Provider;
    // When
    let mode = Provider.provide::<Mode>();
    // Then
    assert_eq!(mode, Mode::Safe);
}

#[test]
fn inject_factories_borrowing_params_of_a_generic_injectable_should_get_values_from_the_provider() {
    // Given
    use std::marker::PhantomData;
    struct Wrapper<T>(T);
    struct Holder<'a>(&'a u8);
    #[injectable]
    struct Field<T: Copy>(
        #[inject(|wrapper: &Wrapper<T>| wrapper.0)] T,
        #[inject(PhantomData)] PhantomData<T>,
    );
    #[inject(|wrapper: &Wrapper<T>| Self(wrapper.0))]
    struct Struct<T: Copy>(T);
    #[inject(|holder: &Holder<'a>| Self(holder.0))]
    struct Borrowed<'a>(&'a u8);
    #[provider]
    struct Provider<'a>(#[provide] Wrapper<u16>, #[provide] Holder<'a>);
    let byte = 3;
    let provider = Provider(Wrapper(7), Holder(&byte));
    // When
    let values = (
        provider.provide::<Field<u16>>().0,
        provider.provide::<Struct<u16>>().0,
        *provider.provide::<Borrowed>().0,
    );
    // Then
    assert_eq!(values, (7, 7, 3));
}

#[test]
fn inject_factory_input_using_a_generic_param_should_be_kept_with_the_injectable_lifetime() {
    // Given
    struct Wrapper<T>(T);
    #[injectable]
    struct Field<'a, T>(#[inject(|wrapper: &'a Wrapper<T>| wrapper)] &'a Wrapper<T>);
    #[inject(|wrapper: &'a Wrapper<T>| Self(wrapper))]
    struct Struct<'a, T>(&'a Wrapper<T>);
    #[provider]
    struct Provider<T>(#[provide] Wrapper<T>);
    let provider = Provider(Wrapper(7u8));
    // When
    let field: Field<u8> = provider.provide();
    let value: Struct<u8> = provider.provide();
    // Then
    assert!(core::ptr::eq(field.0, &provider.0));
    assert!(core::ptr::eq(value.0, &provider.0));
}

#[test]
fn injectable_requesting_a_type_as_a_field_and_as_a_factory_input_should_get_both() {
    // Given
    struct Config(u16);
    #[injectable]
    struct Service<'a> {
        #[inject(|config: &Config| config.0 + 1)]
        port: u16,
        config: &'a Config,
    }
    #[provider]
    struct Provider(#[provide] Config);
    let provider = Provider(Config(8080));
    // When
    let service: Service = provider.provide();
    // Then
    assert_eq!((service.port, service.config.0), (8081, 8080));
}

#[test]
fn inject_factories_with_elided_lifetimes_should_get_values_from_the_provider() {
    // Given
    #[derive(Debug, PartialEq)]
    #[injectable]
    struct Config(#[inject(5)] u16);
    #[injectable]
    struct Wrapper<'a>(&'a Config);
    fn length(value: &str) -> usize {
        value.len()
    }
    #[injectable]
    struct Field(#[inject(|config: &Config| config.0)] u16);
    #[inject(|wrapper: Wrapper<'_>, config: &Config| Self(wrapper.0.0 + config.0))]
    struct Struct(u16);
    // `&str` is higher-ranked in `fn(&str)`: the input is the same type as the `#[provide]`.
    #[injectable]
    struct FnPointer(#[inject(|f: fn(&str) -> usize| f("abc"))] usize);
    #[provider]
    #[provide(&'prov Config, &self.0)]
    #[provide(fn(&str) -> usize, length)]
    struct Provider(Config);
    let provider = Provider(Config(5));
    // When
    let values = (
        provider.provide::<Field>().0,
        provider.provide::<Struct>().0,
        provider.provide::<FnPointer>().0,
    );
    // Then
    assert_eq!(values, (5, 10, 3));
}

#[test]
fn factory_inputs_with_a_lifetime_hidden_in_a_path_should_get_values_from_the_provider() {
    // Given
    #[injectable]
    struct Shared<'a>(&'a u8);
    // `Shared` without `<'_>`: the input's lifetime is elided in a path.
    #[inject(|s: Shared| Self(*s.0))]
    struct OnStruct(u8);
    #[injectable]
    struct OnField(#[inject(|s: Shared| *s.0)] u8);
    #[provider]
    #[provide(u16, |s: Shared| u16::from(*s.0))]
    struct Provider<T>(#[provide] u8, T);
    let provider = Provider(17, ());
    // When
    let values = (
        provider.provide::<OnStruct>().0,
        provider.provide::<OnField>().0,
        provider.provide::<u16>(),
    );
    // Then
    assert_eq!(values, (17, 17, 17));
}

#[test]
fn struct_params_named_like_the_generated_params_should_not_collide() {
    // Given
    use nject::module;
    #[injectable]
    struct A<NjectProvider>(NjectProvider);
    #[inject(Self(42, core::marker::PhantomData))]
    struct B<NjectProvider>(u8, core::marker::PhantomData<NjectProvider>);
    #[injectable]
    #[module]
    #[export(u8, 1)]
    struct Module<NjectProvider>(
        #[inject(core::marker::PhantomData)] core::marker::PhantomData<NjectProvider>,
    );
    #[provider]
    struct Provider<NjectProvider>(#[import] Module<NjectProvider>);
    #[provider]
    struct GenericProvider<Njecty>(core::marker::PhantomData<Njecty>);
    // A type named like the generated params.
    struct Njecty(u8);
    #[provider]
    #[provide(Njecty, Njecty(3))]
    struct NjectyProvider;
    let provider = Provider::<u16>(Module(core::marker::PhantomData));
    let generic_provider = GenericProvider::<u8>(core::marker::PhantomData);
    // When
    let values = (
        provider.provide::<A<u8>>().0,
        provider.provide::<B<u16>>().0,
        provider.provide::<u8>(),
        generic_provider.provide::<B<u8>>().0,
        NjectyProvider.provide::<Njecty>().0,
    );
    // Then
    assert_eq!(values, (1, 42, 1, 42, 3));
}

#[test]
fn provide_attr_types_with_elided_lifetimes_should_borrow_the_provider() {
    // Given
    #[provider]
    #[provide(&u16, &self.0)]
    #[provide(Option<&'_ u32>, None)]
    // `&str` is higher-ranked in `fn(&str)`: it is kept.
    #[provide(fn(&str) -> usize, str::len)]
    struct Provider(u16);
    let provider = Provider(2);
    // When
    let measure = provider.provide::<fn(&str) -> usize>();
    let values = (
        *provider.provide::<&u16>(),
        provider.provide::<Option<&u32>>(),
        measure("four"),
    );
    // Then
    assert_eq!(values, (2, None, 4));
}

#[test]
fn provided_shared_references_should_be_given_for_shorter_lifetimes() {
    // Given
    use core::cell::Cell;
    #[injectable]
    struct Service<'a>(&'a str, &'a u8);
    // `&'static str` and `&'prov u8` give a `Service<'a>` for the shorter lifetime.
    #[provider]
    #[provide(&'static str, "hello")]
    struct StaticAndField(#[provide] u8);
    // Invariant in `'a`: `&'a str` can't be shortened by subtyping the provider.
    #[provider]
    struct InvariantProvider<'a>(
        #[provide] &'a str,
        #[provide] u8,
        #[allow(dead_code)] Cell<&'a ()>,
    );
    fn from_invariant_provider<'a, 'p>(provider: &'p InvariantProvider<'a>) -> Service<'p> {
        provider.provide()
    }
    fn shorter<'long: 'short, 'short>(provider: &'long StaticAndField) -> &'short u8 {
        nject::Provider::<'long, &'short u8>::provide(provider)
    }
    let static_and_field = StaticAndField(42);
    let text = String::from("abc");
    let invariant = InvariantProvider(&text, 9, Cell::new(&()));
    // When
    let service = static_and_field.provide::<Service>();
    let invariant_service = from_invariant_provider(&invariant);
    // Then
    assert_eq!((service.0, *service.1), ("hello", 42));
    assert_eq!((invariant_service.0, *invariant_service.1), ("abc", 9));
    assert_eq!(*shorter(&static_and_field), 42);
}

#[test]
fn provide_attr_on_a_mutable_reference_field_should_reborrow_it() {
    // Given
    #[provider]
    struct Provider<'a>(
        #[provide]
        #[provide(u16, |x| u16::from(*x) + 1)]
        &'a mut u8,
    );
    let mut byte = 4u8;
    let provider = Provider(&mut byte);
    // When
    let values = (*provider.provide::<&u8>(), provider.provide::<u16>());
    // Then
    assert_eq!(values, (4, 5));
}

#[test]
fn provide_attrs_of_the_same_type_should_give_the_last_one_written_and_iterate_all() {
    // Given
    #[provider]
    #[provide(u8, 1)]
    #[provide(u8, 2)]
    #[provide(&u16, &3)]
    // Field attributes are written after the struct's.
    struct Provider(#[provide] u16);
    let provider = Provider(4);
    // When
    let provided = (provider.provide::<u8>(), *provider.provide::<&u16>());
    let bytes = provider.iter::<u8>().collect::<Vec<_>>();
    let shorts = provider.iter::<&u16>().copied().collect::<Vec<_>>();
    // Then
    assert_eq!(provided, (2, 4));
    assert_eq!(bytes, vec![1, 2]);
    assert_eq!(shorts, vec![3, 4]);
}
