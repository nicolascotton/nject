//! The lint attributes on a struct (`allow`, `expect`) also apply to the code generated for it,
//! which repeats its types and contains the expressions of its attributes.
#![deny(unused_qualifications, deprecated)]

use nject::{init, inject, injectable, module, provider};

#[deprecated]
fn deprecated_value() -> u8 {
    1
}

// The expression is only in the generated impl.
#[allow(deprecated)]
#[injectable]
struct Dep(#[inject(deprecated_value())] u8);

// The field type is repeated in the generated impl.
#[allow(unused_qualifications)]
#[injectable]
struct Facade(self::Dep);

#[allow(unused_qualifications, deprecated)]
#[inject(|dep: self::Dep| Self(dep.0 + deprecated_value()))]
struct Injected(u8);

// `expect` is fulfilled by the struct's own field.
#[expect(unused_qualifications)]
#[injectable]
#[module]
#[export(u16, 2)]
struct Module {
    #[export]
    dep: self::Dep,
}

#[allow(unused_qualifications)]
#[injectable]
#[module]
#[export(u32, |dep: self::Dep| u32::from(dep.0))]
struct ExportModule;

#[injectable]
struct Scoped(#[inject(1)] u8);

// The module types are repeated in the impls generated for its imports, and for its scope's.
#[allow(deprecated)]
#[expect(unused_qualifications)]
#[injectable]
#[provider]
#[provide(u64, u64::from(deprecated_value()))]
#[scope(self::Scoped)]
struct Provider(#[import] self::Module, #[import] self::ExportModule);

#[test]
fn lint_attributes_on_a_struct_should_apply_to_its_generated_code() {
    // Given
    let provider: Provider = init!();
    let scope = provider.scope();
    // When
    let facade = provider.provide::<Facade>();
    let injected = provider.provide::<Injected>();
    let values = (
        provider.provide::<u16>(),
        provider.provide::<u32>(),
        scope.provide::<u64>(),
        provider.provide::<&Dep>().0,
        scope.provide::<&Scoped>().0,
    );
    // Then
    assert_eq!((facade.0.0, injected.0), (1, 2));
    assert_eq!(values, (2, 1, 1, 1, 1));
}
