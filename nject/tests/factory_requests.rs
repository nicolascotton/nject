use nject::{Lazy, init, inject, injectable, module, provider};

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
fn fields_use_the_completed_outer_provider_for_iteration() {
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
