use nject::{All, Lazy, Previous, init, inject, injectable, module, provider};

#[test]
fn same_output_collections_skip_factories_and_caches() {
    #[module]
    struct First(#[lazy(|| 3)] Lazy<u32>);
    #[module]
    #[export(&u32, &5)]
    #[export(&u32, |mut xs: All<&u32>| xs.nth(1).unwrap())]
    struct Second;
    #[provider]
    struct App(#[import] First, #[import] Second);
    let app = App(First(Lazy::uninit()), Second);
    assert_eq!(*app.provide::<&u32>(), 5);
    assert!(!app.0.0.is_initialized());

    fn skipped() -> u32 {
        panic!("skipped factory executed")
    }
    #[injectable]
    #[provider]
    #[provide(u32, skipped())]
    #[provide(u32, 5)]
    #[provide(u32, skipped())]
    #[provide(u32, |mut a: All<u32>, mut b: All<u32>, c: All<u32>| {
        a.nth(1).unwrap() + b.nth_back(1).unwrap() + c.count() as u32
    })]
    struct Built(u32);
    let built: Built = init!();
    assert_eq!(built.0, 13);
    assert_eq!(built.provide::<u32>(), 13);
    #[module]
    #[export(u32, skipped())]
    #[export(u32, 7)]
    #[export(u32, |xs: All<u32>| xs.last().unwrap())]
    struct Last;
    #[provider]
    struct Outer(#[import] Last);
    assert_eq!(Outer(Last).provide::<u32>(), 7);
}

#[test]
fn staged_decorators_fall_back_only_when_the_local_prefix_is_empty() {
    #[injectable]
    #[module]
    #[export(u32, 10)]
    struct Boot;
    #[injectable]
    #[provider]
    #[provide(u32, |xs: All<u32>| xs.sum::<u32>() + 1)]
    struct Sum(u32);
    #[injectable]
    #[module]
    #[export(u32, |xs: All<u32>| xs.sum::<u32>() + 1)]
    struct Add;
    #[injectable]
    #[provider]
    struct Imported(#[import] Add, u32);
    #[injectable]
    #[provider]
    #[provide(u32, 4)]
    #[provide(u32, |xs: All<u32>| xs.sum::<u32>() + 1)]
    struct Local(u32);
    #[injectable]
    #[module]
    #[export(u32, 4)]
    #[export(u32, |xs: All<u32>| xs.sum::<u32>() + 1)]
    struct LocalModule;
    #[injectable]
    #[provider]
    struct WithLocal(#[import] LocalModule, u32);
    let sum: Sum = init!(Boot);
    let imported: Imported = init!(Boot);
    let local: Local = init!(Boot);
    assert_eq!((sum.0, imported.1, local.0), (11, 11, 5));
    let local: WithLocal = init!(Boot);
    assert_eq!(local.1, 5);
    assert_eq!(sum.provide::<u32>(), 1);
}

#[test]
fn explicit_previous_in_lazy_factories_uses_the_exported_reference() {
    struct Value(u32);
    #[module]
    #[export(&Value, &Value(4))]
    struct Layer(#[lazy(|v: Previous<&Value>| Value(v.0 + 1))] Lazy<Value>);
    #[provider]
    struct Root(
        #[import] Layer,
        #[lazy(|v: Previous<&Value>| Value(v.0 + 1))] Lazy<Value>,
    );
    let root = Root(Layer(Lazy::uninit()), Lazy::uninit());
    assert_eq!(root.provide::<&Value>().0, 6);
}

#[test]
fn qualified_types_with_marker_names_remain_ordinary_dependencies() {
    mod user {
        #[nject::injectable]
        pub struct All<T>(pub T);
        #[nject::injectable]
        pub struct Previous<T>(pub T);
    }
    #[provider]
    #[provide(u8, 7)]
    #[provide(u16, |a: user::All<u8>, b: user::Previous<u8>| u16::from(a.0 + b.0))]
    struct App;
    assert_eq!(App.provide::<u16>(), 14);
    {
        use user::All;
        #[provider]
        #[provide(u8, 7)]
        struct Cache(#[lazy] Lazy<All<u8>>);
        assert_eq!(Cache(Lazy::uninit()).provide::<&All<u8>>().0, 7);
    }
}

#[test]
fn markers_from_macro_fragments_and_parentheses_keep_their_meaning() {
    struct Value(u32);
    // A `$t:ty` fragment reaches the attributes as an invisible group around the type.
    macro_rules! numbers {
        ($all:ty, $previous:ty, $previous_ref:ty) => {
            #[module]
            #[export(u8, 1)]
            #[export(u8, |x: $previous| x + 1)]
            struct Numbers;
            #[injectable]
            struct Total(#[inject(|xs: $all| xs.map(u32::from).sum())] u32);
            #[provider]
            #[provide(u8, |x: $previous| x * 10)]
            #[provide(u32, |xs: $all| xs.map(u32::from).sum())]
            #[provide(&Value, &Value(4))]
            struct App(
                #[import] Numbers,
                #[lazy(|v: $previous_ref| Value(v.0 + 1))] Lazy<Value>,
            );
        };
    }
    numbers!(All<u8>, Previous<u8>, Previous<&Value>);
    let app = App(Numbers, Lazy::uninit());
    assert_eq!(app.iter::<u8>().collect::<Vec<_>>(), [1, 2, 20]);
    assert_eq!(app.provide::<u32>(), 23);
    assert_eq!(app.provide::<Total>().0, 23);
    assert_eq!(app.provide::<&Value>().0, 5);

    // Rust warns about the parentheses, as for any closure input.
    #[allow(unused_parens)]
    #[provider]
    #[provide(u8, 3)]
    #[provide(u8, |x: (Previous<u8>)| x + 1)]
    #[provide(u32, |xs: (All<u8>)| xs.map(u32::from).sum())]
    struct Parenthesized;
    assert_eq!(Parenthesized.provide::<u8>(), 4);
    assert_eq!(Parenthesized.provide::<u32>(), 7);

    // A bare `#[lazy]` still asks for a user type named `All` as written.
    mod user {
        #[nject::injectable]
        pub struct All<T>(pub T);
    }
    {
        use user::All;
        macro_rules! cache {
            ($ty:ty) => {
                #[provider]
                #[provide(u8, 7)]
                struct Cache(#[lazy] Lazy<$ty>);
            };
        }
        cache!(All<u8>);
        assert_eq!(Cache(Lazy::uninit()).provide::<&All<u8>>().0, 7);
    }
}

#[test]
fn all_is_an_iter_in_every_kind_of_factory() {
    // Only compiles for an `Iter`, which is cloneable, printable and double-ended.
    fn total<'p, P: nject::Iterable<'p, u8>>(xs: nject::Iter<'p, P, u8>) -> u8 {
        assert!(format!("{:?}", xs.clone()).starts_with("Iter"));
        assert_eq!(xs.len(), xs.clone().count());
        xs.rev().sum()
    }
    // Qualified paths name the same input, even with the import.
    #[allow(unused_qualifications)]
    #[module]
    #[export(u8, 1)]
    // Its own output: the exports before it.
    #[export(u8, |xs: nject::All<u8>| total(xs) + 1)]
    // Another output: the provider's sources.
    #[export(u16, |xs: All<u8>| total(xs).into())]
    struct Numbers;
    #[injectable]
    struct Injected(#[inject(|xs: All<u8>| total(xs))] u8);
    #[allow(unused_qualifications)]
    #[provider]
    #[provide(u8, |xs: ::nject::All<u8>| total(xs) + 7)]
    // A body using `self` gets its inputs as arguments.
    #[provide(u32, |xs: All<u8>| u32::from(total(xs)) + u32::from(self.provide::<u16>()))]
    struct App(
        #[import] Numbers,
        #[lazy(|xs: All<u8>| u64::from(total(xs)))] Lazy<u64>,
    );
    let app = App(Numbers, Lazy::uninit());
    assert_eq!(app.iter::<u8>().collect::<Vec<_>>(), [1, 2, 10]);
    assert_eq!(app.provide::<u16>(), 13);
    assert_eq!(app.provide::<Injected>().0, 13);
    assert_eq!(app.provide::<u32>(), 26);
    assert_eq!(*app.provide::<&u64>(), 13);

    // A module importing modules gives its private matches.
    #[module]
    #[export(u64, |xs: All<u8>| total(xs).into())]
    struct Wrapper(#[import] Numbers);
    #[provider]
    struct Outer(#[import] Wrapper);
    assert_eq!(Outer(Wrapper(Numbers)).provide::<u64>(), 3);

    // While a provider is created, the sources before a factory.
    #[injectable]
    #[provider]
    #[provide(u8, 2)]
    #[provide(u8, |xs: All<u8>| total(xs) + 1)]
    struct Staged(u8);
    let staged: Staged = init!();
    assert_eq!((staged.0, staged.provide::<u8>()), (3, 3));
}

#[test]
fn staged_collection_can_keep_a_named_external_borrow() {
    #[module]
    #[export(u32, *self.0)]
    struct Numbers<'a>(&'a u32);
    #[injectable]
    #[provider]
    struct Built<'a>(
        #[import] Numbers<'a>,
        #[inject(|mut xs: All<&'a u8>| xs.next().unwrap())] &'a u8,
        #[inject(|xs: All<u32>| xs.sum())] u32,
    );
    #[provider]
    #[provide(Numbers<'prov>, Numbers(&self.1))]
    struct Outer(#[provide] u8, u32);
    let outer = Outer(5, 42);
    let built = outer.provide::<Built>();
    assert!(core::ptr::eq(built.1, &outer.0));
    assert_eq!(built.2, 42);
}

#[test]
fn staged_struct_factories_can_aggregate_earlier_sources() {
    #[injectable]
    #[provider]
    #[provide(u32, 2)]
    #[provide(u32, 3)]
    #[provide(u32, |ns: All<u32>| ns.sum())]
    #[provide(String, |ns: All<u32>| ns.sum::<u32>().to_string())]
    struct Built(u32, String);
    let built: Built = init!();
    assert_eq!(built.0, 5);
    assert_eq!(built.1, "10");
    assert_eq!(built.1, built.provide::<String>());
}

#[test]
fn staged_collection_requests_see_only_ready_sources_and_can_fall_back() {
    #[module]
    #[injectable]
    #[export(u32, 3)]
    #[export(String, |xs: All<u32>, ys: All<u16>| format!("{}:{}", xs.sum::<u32>(), ys.sum::<u16>()))]
    struct Numbers;
    #[provider]
    #[injectable]
    struct Built(
        #[import] Numbers,
        #[inject(4)]
        #[provide(u32, |n| *n)]
        u32,
        String,
        Sum,
        #[inject(|ns: All<u32>| ns.sum())] u32,
        #[inject(7)]
        #[provide(u32, |n| *n)]
        u32,
    );
    #[provider]
    #[provide(u32, 99)]
    #[provide(u16, 10)]
    struct Outer;
    let built = Outer.provide::<Built>();
    assert_eq!(built.2, "7:10");
    assert_eq!(built.3.0, 7);
    assert_eq!(built.4, 7);
    assert_eq!(built.provide::<String>(), "14:0");
}

#[test]
fn lazy_export_can_aggregate_earlier_values_of_its_own_type() {
    struct Cost(u32);
    #[module]
    #[export(&Cost, &Cost(2))]
    struct Totals(#[lazy(|xs: All<&Cost>| Cost(xs.map(|x| x.0).sum()))] Lazy<Cost>);
    #[provider]
    struct App(#[import] Totals);
    let app = App(Totals(Lazy::uninit()));
    let total = app.provide::<&Cost>();
    assert_eq!(total.0, 2);
    assert!(core::ptr::eq(total, app.provide::<&Cost>()));
}

#[test]
fn an_indirect_collection_respects_the_calling_decorators_position() {
    struct Sum(u32);
    #[provider]
    #[provide(u32, 17)]
    #[provide(Sum, |xs: All<u32>| Sum(xs.sum()))]
    #[provide(u32, self.provide::<Sum>().0 + 1)]
    struct App;
    assert_eq!(App.provide::<u32>(), 18);
    assert_eq!(App.provide::<Sum>().0, 35);
}

#[test]
fn export_aggregates_earlier_modules_then_earlier_exports_but_never_itself() {
    type Alias = u32;
    #[injectable]
    #[module]
    #[export(u32, 3)]
    struct Base;
    #[injectable]
    #[module]
    #[export(u32, 4)]
    #[export(u32, |before: All<Alias>| before.sum())]
    struct Aggregate;
    #[provider]
    struct App(#[import] Base, #[import] Aggregate, #[import] Aggregate);
    let app = App(Base, Aggregate, Aggregate);
    assert_eq!(app.provide::<u32>(), 18);
    assert_eq!(app.iter::<u32>().collect::<Vec<_>>(), [3, 4, 7, 4, 18]);
    let listed: u32 = init!(Base, Aggregate, Aggregate);
    assert_eq!(listed, 18);
    #[injectable]
    #[provider]
    struct Built(#[import] Base, #[import] Aggregate, u32);
    let built: Built = init!();
    assert_eq!(built.2, 7);
}

#[test]
fn all_of_the_factory_output_visits_only_earlier_values() {
    type Amount = u32;
    #[provider]
    #[provide(u32, |xs: All<Amount>| xs.sum::<u32>() + 1)]
    #[provide(u32, 3)]
    #[provide(Amount, |xs: All<u32>| xs.sum())]
    #[provide(u32, 10)]
    struct Root;
    assert_eq!(Root.iter::<u32>().collect::<Vec<_>>(), [1, 3, 4, 10]);
}

#[module]
#[injectable]
#[export(u32, 1)]
#[export(u32, |inner: Previous<u32>| inner + 1)]
#[export(String, |values: All<u32>| values.sum::<u32>().to_string())]
struct Numbers;

#[inject(|values: All<u32>| Self(values.sum()))]
struct Sum(u32);

#[test]
fn all_and_previous_use_the_requesting_provider_and_scope() {
    type Alias = u32;
    #[provider]
    #[injectable]
    #[scope(#[arg] #[provide(u32, |n| *n)] u32)]
    #[provide(u32, |n: Previous<Alias>| n * 2)]
    #[provide(usize, |values: All<u32>| values.rev().len())]
    #[provide(u64, self.provide::<usize>() as u64)]
    struct App {
        #[import]
        numbers: Numbers,
        #[lazy(|values: All<u32>| values.collect())]
        cached: Lazy<Vec<u32>>,
    }
    let app: App = init!();
    let scope = app.scope(8);
    assert_eq!(scope.provide::<&Vec<u32>>(), &[1, 2, 4]);
    assert_eq!(app.provide::<u32>(), 4);
    assert_eq!(app.provide::<Sum>().0, 7);
    assert_eq!(scope.provide::<Sum>().0, 15);
    assert_eq!(scope.provide::<String>(), "15");
    assert_eq!(scope.provide::<usize>(), 4);
    assert_eq!(app.provide::<u64>(), 3);
}

#[test]
fn collection_inputs_are_lazy_and_may_borrow_the_provider() {
    fn skipped() -> &'static str {
        panic!("must not evaluate a skipped source")
    }
    #[provider]
    #[provide(&str, "first")]
    #[provide(&str, skipped())]
    #[provide(&str, &self.0)]
    #[provide(String, |words: All<&str>| words.last().unwrap().to_owned())]
    struct App(String);
    #[injectable]
    struct Initial<'a>(#[inject(|mut words: All<&'a str>| words.next().unwrap())] &'a str);
    let app = App("last".into());
    assert_eq!(app.provide::<String>(), "last");
    assert_eq!(app.provide::<Initial>().0, "first");
}

#[test]
fn fields_fall_back_to_the_outer_provider_for_iteration() {
    #[injectable]
    #[provider]
    struct Services {
        #[provide]
        #[inject(3)]
        first: u32,
        #[inject(|values: All<u32>| values.sum())]
        sum: u32,
    }
    #[provider]
    #[provide(u32, 10)]
    #[provide(u32, 20)]
    #[scope(#[arg] u16)]
    #[scope(#[inject(|values: All<u32>| values.sum::<u32>() as usize)] usize)]
    struct Outer;
    let services = Outer.provide::<Services>();
    assert_eq!(*services.provide::<&u32>(), 3);
    assert_eq!(services.sum, 30);
    assert_eq!(*Outer.scope(0).provide::<&usize>(), 30);
}

#[test]
fn inputs_of_the_same_type_match_whatever_the_spelling_of_the_borrow() {
    struct Config(u8);
    #[injectable]
    struct Other;
    // `&Config`, `&'_ Config` and `&'prov Config` are the same input: in the same factory, or in
    // several factories of a struct, adjacent or not.
    #[injectable]
    struct Fields(
        #[inject(|c: &Config| c.0)] u8,
        Other,
        #[inject(|c: &'prov Config| c.0 + 1)] u8,
        #[inject(|c: &'_ Config, d: &Config| c.0 + d.0)] u8,
    );
    #[inject(|c: &Config, d: &'prov Config| Self(c.0 * d.0))]
    struct Typed(u8);
    #[injectable]
    #[module]
    #[export(u32, |c: &Config| c.0 as u32)]
    #[export(u32, |c: &'prov Config| c.0 as u32 + 1)]
    struct Numbers;
    #[injectable]
    #[provider]
    #[provide(&'prov Config, &Config(2))]
    #[provide(u16, |c: &Config, d: &'prov Config| (c.0 + d.0) as u16)]
    struct App {
        #[import]
        numbers: Numbers,
        #[lazy(|c: &Config, d: &'_ Config| (c.0 * 10 + d.0) as u64)]
        lazy: Lazy<u64>,
    }
    let app: App = init!();
    let fields = app.provide::<Fields>();
    assert_eq!((fields.0, fields.2, fields.3), (2, 3, 4));
    assert_eq!(app.provide::<Typed>().0, 4);
    assert_eq!(app.iter::<u32>().collect::<Vec<_>>(), [2, 3]);
    assert_eq!(app.provide::<u16>(), 4);
    assert_eq!(*app.provide::<&u64>(), 22);
}
