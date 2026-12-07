use nject::{init, injectable, module, provider};

#[test]
fn conditional_struct_attributes_keep_declaration_order() {
    #[provider]
    #[provide(u8, 1)]
    #[cfg_attr(all(), provide(u8, 2))]
    struct P;
    #[module]
    #[cfg_attr(all(), export(u16, 1))]
    #[export(u16, 2)]
    struct M;
    #[provider]
    struct Root(#[import] M);
    assert_eq!(P.provide::<u8>(), 2);
    assert_eq!(Root(M).iter::<u16>().collect::<Vec<_>>(), [1, 2]);
}

#[test]
fn configured_fields_control_injection_selection_and_scope_imports() {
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
    struct P {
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

    let p: P = init!();
    assert_eq!(p.provide::<&Value>().0, 21);
    assert_eq!(p.provide::<u32>(), 42);
    assert_eq!(p.scope(0).iter::<u16>().collect::<Vec<_>>(), [21]);
}

#[test]
fn mutually_exclusive_tuple_fields_keep_their_actual_indices_and_precedence() {
    #[module]
    #[export(u8, self.0)]
    struct M(u8);
    #[provider]
    #[scope(#[arg] u32)]
    struct P(
        #[cfg(any())]
        #[import]
        M,
        #[import] M,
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
    let p = P(M(1), 2);
    let s = p.scope(0);
    assert_eq!(p.provide::<u8>(), 2);
    assert_eq!(s.provide::<u8>(), 2);
    assert_eq!(p.iter::<u8>().collect::<Vec<_>>(), [1, 2]);
    assert_eq!(s.iter::<u8>().collect::<Vec<_>>(), [1, 2]);
}
