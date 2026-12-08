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
