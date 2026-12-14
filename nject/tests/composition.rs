use nject::{Lazy, init, injectable, module, provider};

#[module]
#[injectable]
#[export(u32, 7)]
struct Settings;

#[module]
#[injectable]
#[export(u32, |inner: u32| inner + 1)]
struct PlusOne;

#[test]
fn private_imports_feed_fields_and_exports_without_overriding_the_outer_provider() {
    #[module]
    #[injectable]
    #[export(String, |port: u32, name: &str| format!("{name}:{port}"))]
    struct Private(#[import] Settings, #[export] u32);

    #[provider]
    #[provide(&str, "app")]
    #[provide(u32, 123)]
    struct App(#[import] Private);
    let app = App(init!());
    assert_eq!(*app.provide::<&u32>(), 7);
    assert_eq!(app.provide::<String>(), "app:7");
    assert_eq!(app.iter::<u32>().collect::<Vec<_>>(), [123]);
}

#[test]
fn forwards_only_public_children_through_generic_layers_and_in_order() {
    #[module]
    #[export(u32, |inner: u32| inner * 2)]
    struct Bundle(
        #[import] Settings,
        #[import]
        #[export]
        PlusOne,
    );
    #[module]
    struct Wrap<T>(
        #[import]
        #[export]
        T,
    );
    #[provider]
    struct App(#[import] Wrap<Bundle>);
    let app = App(Wrap(Bundle(Settings, PlusOne)));
    assert_eq!(app.provide::<u32>(), 16);
    assert_eq!(app.iter::<u32>().collect::<Vec<_>>(), [8, 16]);
}

#[test]
fn forwarded_lazy_values_are_owned_by_their_parent_and_excluded_during_construction() {
    #[module]
    #[injectable]
    #[export(&'static str, "eager")]
    struct Pool(#[lazy(|port: u32| port.to_string())] Lazy<String>);
    #[module]
    #[injectable]
    struct Infrastructure(
        #[import] Settings,
        #[import]
        #[export]
        Pool,
    );
    #[provider]
    #[injectable]
    #[scope(#[arg] u32)]
    struct App(#[import] Infrastructure, #[inject(|v: &str| v.len())] usize);
    let app: App = init!();
    assert_eq!(app.1, 5);
    assert!(!app.0.1.0.is_initialized());
    let scope = app.scope(3);
    let value = scope.provide::<&String>();
    assert_eq!(value, "7");
    assert!(core::ptr::eq(value, app.provide::<&String>()));
}
