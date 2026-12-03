//! Fields and attributes disabled by `cfg` (or enabled by `cfg_attr`) are ignored, and tuple fields
//! keep their actual indices.
use nject::{init, injectable, module, provider};

#[test]
fn conditional_struct_attributes_should_keep_their_declaration_order() {
    // Given
    #[provider]
    #[cfg_attr(any(), provide(u8, 1))]
    #[cfg_attr(all(), provide(u8, 2))]
    struct Provider;
    #[module]
    #[cfg_attr(all(), export(u16, 1))]
    #[export(u16, 2)]
    struct Module;
    #[provider]
    struct Root(#[import] Module);
    // When
    let value = Provider.provide::<u8>();
    let values = Root(Module).iter::<u16>().collect::<Vec<_>>();
    // Then
    assert_eq!(value, 2);
    assert_eq!(values, [1, 2]);
}

#[test]
fn configured_fields_should_control_injection_imports_and_provides() {
    // Given
    #[injectable]
    struct Value(#[inject(21)] u8);
    #[module]
    #[injectable]
    #[export(u16, u16::from(self.0.0))]
    struct Numbers(
        #[cfg(any())]
        #[export]
        Undefined,
        #[cfg_attr(all(), export)] Value,
    );
    #[injectable]
    #[provider]
    #[cfg_attr(all(), scope(#[arg] u8))]
    struct Provider {
        #[cfg(any())]
        #[import]
        not_installed: MissingModule,
        #[cfg_attr(all(), cfg(any()))]
        #[provide]
        not_built: MissingValue,
        #[cfg_attr(all(), import)]
        numbers: Numbers,
        #[cfg_attr(all(), provide(u32, |n| u32::from(*n)))]
        #[inject(42)]
        number: u8,
    }
    let provider: Provider = init!();
    // When
    let values = (
        provider.provide::<&Value>().0,
        provider.provide::<u32>(),
        provider.scope(0).iter::<u16>().collect::<Vec<_>>(),
    );
    // Then
    assert_eq!(values, (21, 42, vec![21]));
}

#[test]
fn disabled_tuple_fields_should_not_shift_the_indices_of_the_others() {
    // Given
    #[module]
    #[export(u16, self.0)]
    struct Module(u16);
    #[provider]
    #[scope(#[arg] u32)]
    struct Provider(
        #[cfg(any())]
        #[import]
        Module,
        #[import] Module,
        #[cfg(any())]
        #[provide(u8, |bad, factory| 0)]
        Undefined,
        #[cfg(test)]
        #[provide(u8, |p| *p)]
        u8,
        #[cfg(any())]
        #[provide(u8, |x| *x)]
        u8,
    );
    let provider = Provider(Module(1), 2);
    let scope = provider.scope(0);
    // When
    let values = (
        provider.provide::<u8>(),
        scope.provide::<u8>(),
        scope.iter::<u16>().collect::<Vec<_>>(),
    );
    // Then
    assert_eq!(values, (2, 2, vec![1]));
}
