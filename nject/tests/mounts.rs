use nject::{Lazy, init, injectable, module, provider};

#[injectable]
#[module]
#[export(u32, |previous: u32| previous + self.0)]
struct Layer(#[inject(1)] u32);

#[test]
fn repeated_borrowed_imports_are_separate_sources_even_when_the_references_alias() {
    #[module]
    struct Settings(#[export] u16);
    type Ref<'a> = &'a Settings;
    #[provider]
    struct Root<'a>(
        #[import] Ref<'a>,
        #[import] &'a Settings,
        #[import] Settings,
    );
    let shared = Settings(2);
    let root = Root(&shared, &shared, Settings(3));
    assert_eq!(root.iter::<&u16>().copied().collect::<Vec<_>>(), [2, 2, 3]);
    assert!(core::ptr::eq(root.provide::<&u16>(), &root.2.0));
}

#[test]
fn decorators_resolve_relative_to_the_import_even_through_aliases_and_generics() {
    type Alias = Layer;
    #[module]
    #[export(u32, 10)]
    struct Start;
    #[provider]
    #[scope(#[arg] #[import] Layer)]
    struct Root<M>(
        #[import] Start,
        #[import] Layer,
        #[import] Alias,
        #[import] M,
    );
    let app = Root(Start, Layer(1), Layer(2), Layer(4));
    assert_eq!(app.provide::<u32>(), 17);
    let scope = app.scope(Layer(8));
    assert_eq!(scope.provide::<u32>(), 25);
    assert_eq!(
        scope.iter::<u32>().collect::<Vec<_>>(),
        [10, 11, 13, 17, 25]
    );
}

#[test]
fn temporary_providers_also_distinguish_imports() {
    #[module]
    #[injectable]
    #[export(u32, 0)]
    struct Start;
    #[provider]
    #[injectable]
    struct Root(#[import] Start, #[import] Layer, #[import] Layer, u32);
    let root: Root = init!();
    assert_eq!(root.3, 2);
}

#[test]
fn root_and_scoped_instances_have_distinct_lazy_owners() {
    struct Config(u32);
    struct Value(u32);
    #[module]
    #[injectable]
    struct Cache(#[lazy(|c: &Config| Value(c.0))] Lazy<Value>);
    #[provider]
    #[scope(#[arg] Config)]
    #[scope(#[import] Cache)]
    struct App(#[provide] Config, #[import] Cache);
    let app = App(Config(1), init!());
    let scope = app.scope(Config(2));
    let values = scope.iter::<&Value>().collect::<Vec<_>>();
    assert_eq!((values[0].0, values[1].0), (1, 2));
    assert!(core::ptr::eq(values[0], app.provide::<&Value>()));
    assert!(core::ptr::eq(values[1], scope.provide::<&Value>()));
}
