use nject::{All, Lazy, init, injectable, module, provider};

#[test]
fn provider_and_module_share_imports_in_both_attribute_orders() {
    #[module]
    #[provider]
    struct First<T>(
        #[import]
        #[export]
        T,
        #[import] Settings,
    );
    #[provider]
    #[module]
    struct Second<T>(
        #[import]
        #[export]
        T,
        #[import] Settings,
    );
    #[module]
    #[export(u32, 3)]
    struct Child;
    #[provider]
    struct App(#[import] First<Child>, #[import] Second<Child>);
    let app = App(First(Child, Settings), Second(Child, Settings));
    assert_eq!(app.0.provide::<u32>(), 7);
    assert_eq!(app.1.provide::<u32>(), 7);
    assert_eq!(app.iter::<u32>().collect::<Vec<_>>(), [3, 3]);
}

#[test]
fn a_dual_role_module_can_share_input_free_child_caches() {
    #[module]
    struct Child(#[lazy(|| String::from("shared"))] Lazy<String>);
    #[module]
    #[provider]
    struct Parent(
        #[import]
        #[export]
        Child,
    );
    #[provider]
    struct Root(#[import] Parent);
    let root = Root(Parent(Child(Lazy::uninit())));
    assert!(core::ptr::eq(
        root.0.provide::<&String>(),
        root.provide::<&String>()
    ));
}

#[test]
fn nested_factories_can_inject_an_exact_lifetime_scope() {
    struct Ref<'a>(&'a u32);
    #[injectable]
    struct Service<'a>(&'a AppScope<'a>);
    #[module]
    #[export(u32, |scope: &AppScope, service: Service| {
        assert!(core::ptr::eq(scope, service.0));
        *scope.0.0
    })]
    struct Bundle(#[import] Settings);
    #[module]
    struct Wrap(
        #[import]
        #[export]
        Bundle,
    );
    #[provider]
    #[scope(#[arg] Ref<'scope>)]
    #[provide(String, self.provide::<u32>().to_string())]
    struct App(#[import] Wrap);
    let n = 19;
    let app = App(Wrap(Bundle(Settings)));
    let scope = app.scope(Ref(&n));
    assert_eq!(scope.provide::<u32>(), n);
    assert_eq!(scope.provide::<String>(), "19");
}

#[test]
fn forwarded_aggregates_exclude_lazy_siblings_during_initialization() {
    #[injectable]
    #[module]
    #[export(&u32, &3)]
    struct First(#[lazy(|| 4)] Lazy<u32>);
    #[injectable]
    #[module]
    #[export(&u32, |xs: All<&u32>| if xs.copied().sum::<u32>() == 3 { &30 } else { &70 })]
    struct Last;
    #[injectable]
    #[module]
    struct Bundle(
        #[import] First,
        #[import]
        #[export]
        Last,
    );
    #[injectable]
    #[provider]
    struct App(#[import] Bundle, #[inject(|n: &u32| *n)] u32);
    let app: App = init!();
    assert_eq!(app.1, 30);
    assert_eq!(*app.provide::<&u32>(), 70);
}

#[test]
fn private_lazy_exports_are_unavailable_until_the_outer_provider_is_complete() {
    #[injectable]
    #[module]
    #[export(&u32, &3)]
    struct Child(#[lazy(|| 4)] Lazy<u32>);
    #[injectable]
    #[module]
    #[export(String, |n: &u32, xs: All<&u32>| format!("{n}:{}", xs.copied().sum::<u32>()))]
    struct Bundle(#[import] Child);
    #[injectable]
    #[provider]
    struct App(#[import] Bundle, String);
    let listed: String = init!(Bundle);
    assert_eq!(listed, "3:3");
    let app: App = init!();
    assert_eq!(app.1, "3:3");
    assert!(!app.0.0.0.is_initialized());
    assert_eq!(app.provide::<String>(), "4:7");
}

#[test]
fn same_type_collections_stop_at_the_nearest_layer_with_earlier_values() {
    struct Missing;
    #[module]
    #[export(u32, |_: Missing| 99)]
    struct Outer;
    #[module]
    #[export(u32, |xs: All<u32>| xs.sum::<u32>() + 1)]
    struct Sum;
    #[module]
    #[export(u32, |xs: All<u32>| xs.sum())]
    struct Composite(#[import] Settings, #[import] Sum);
    #[provider]
    struct App(#[import] Outer, #[import] Composite);
    let app = App(Outer, Composite(Settings, Sum));
    // Neither the composite nor its second child needs the shadowed outer factory.
    assert_eq!(app.provide::<u32>(), 7 + 8);
}

#[test]
fn private_imports_form_one_layer_for_direct_transitive_iterated_and_lazy_requests() {
    #[module]
    #[export(u32, self.0)]
    struct Value(u32);
    #[injectable]
    struct Service(u32, #[inject(|xs: All<u32>| xs.collect())] Vec<u32>);
    struct Result(u32, Vec<u32>, Service);
    #[module]
    #[export(Result, |x: u32, xs: All<u32>, service: Service| Result(x, xs.collect(), service))]
    struct Parent(#[import] Value, #[import] Value, #[lazy] Lazy<Service>);
    #[provider]
    #[provide(u32, 99)]
    struct App(#[import] Parent);
    let app = App(Parent(Value(1), Value(2), Lazy::uninit()));
    let Result(x, xs, Service(y, ys)) = app.provide();
    assert_eq!((x, xs, y, ys), (2, vec![1, 2], 2, vec![1, 2]));
    let cached = app.provide::<&Service>();
    assert_eq!(cached.0, 2);
    assert_eq!(cached.1, [1, 2]);
    assert_eq!(app.iter::<u32>().collect::<Vec<_>>(), [99]);
}

#[test]
fn children_can_borrow_from_parent_exports_and_root_through_several_layers() {
    struct Config(String);
    #[injectable]
    struct Service<'a>(&'a Config, u16);
    #[module]
    #[export(Service<'prov>, |service: ServiceInput| Service(service.0, service.1))]
    struct Child;
    #[injectable]
    struct ServiceInput<'a>(&'a Config, u16);
    #[module]
    #[export(u16, 42)]
    struct Middle(
        #[import]
        #[export]
        Child,
    );
    #[module]
    struct Parent<M>(
        #[import]
        #[export]
        M,
    );
    #[provider]
    #[provide(u16, 0)]
    struct Root(#[provide] Config, #[import] Parent<Middle>);
    let root = Root(Config("root".into()), Parent(Middle(Child)));
    let service = root.provide::<Service>();
    assert!(core::ptr::eq(service.0, &root.0));
    assert_eq!(service.0.0, "root");
    assert_eq!(service.1, 42);
    assert_eq!(root.iter::<Service>().next().unwrap().1, 42);
}

#[test]
fn nested_child_caches_resolve_from_the_owner_even_when_a_scope_requests_first() {
    struct Cached(u16);
    #[module]
    struct Child(#[lazy(|x:u16| Cached(x))] Lazy<Cached>);
    #[module]
    struct Parent(
        #[import]
        #[export]
        Child,
    );
    #[provider]
    #[provide(u16, 1)]
    #[scope(#[arg] #[provide(u16, |x| *x)] u16)]
    struct Root(#[import] Parent);
    let root = Root(Parent(Child(Lazy::uninit())));
    let scope = root.scope(9);
    let cached = scope.iter::<&Cached>().next().unwrap();
    assert_eq!(cached.0, 1);
    assert!(core::ptr::eq(cached, root.provide::<&Cached>()));
}

#[test]
fn forwarded_decorators_fall_back_to_the_previous_outer_slot() {
    #[module]
    struct Layer(
        #[import]
        #[export]
        PlusOne,
    );
    #[provider]
    struct App(#[import] Settings, #[import] Layer, #[import] Layer);
    let app = App(Settings, Layer(PlusOne), Layer(PlusOne));
    assert_eq!(app.iter::<u32>().collect::<Vec<_>>(), [7, 8, 9]);
    assert_eq!(app.provide::<u32>(), 9);
}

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
