use nject::{All, Previous, init, injectable, module, provider};

#[test]
fn a_zero_input_constructor_can_still_be_overridden_by_a_borrowing_export() {
    #[module]
    #[injectable]
    #[export(Name<'prov>, Name(&self.0))]
    #[export(Generic<&'prov str>, Generic(&self.0))]
    struct Config(#[inject(String::from("configured"))] String);
    #[module]
    #[injectable]
    #[export(&str, self.0)]
    struct Name<'a>(#[inject("default")] &'a str);
    init! { let name: &str = Config, Name<'_>; }
    assert_eq!(name, "configured");
    #[module]
    #[injectable]
    struct Generic<T: Default>(
        #[export]
        #[inject(Default::default())]
        T,
    );
    type Alias<'a> = Generic<&'a str>;
    init! { let hidden: &&str = Config, Alias; }
    assert_eq!(*hidden, "configured");
}

#[test]
fn reuse_preserves_the_destination_provider_and_import_order() {
    #[injectable]
    #[module]
    #[export(u32, 11)]
    struct First;
    #[injectable]
    #[module]
    #[export(u32, 22)]
    struct Second;
    #[injectable]
    #[module]
    struct Cache(u32);
    #[injectable]
    #[provider]
    #[provide(u32, 42)]
    struct App(#[import] Cache);
    #[injectable]
    #[provider]
    struct Ordered(#[import] First, #[import] Cache, #[import] Second);
    #[injectable]
    #[provider]
    struct FromList(#[import] Cache);
    let app: App = init!(First, Cache);
    let ordered: Ordered = init!(First, Second, Cache);
    let from_list: FromList = init!(First, Cache, Second);
    assert_eq!(app.0.0, 42);
    assert_eq!(ordered.1.0, 11);
    assert_eq!(from_list.0.0, 22);
}

#[test]
fn listed_modules_drop_in_reverse_order_including_during_unwinding() {
    use std::cell::RefCell;
    thread_local!(static LOG: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) });
    #[injectable]
    #[module]
    struct Guard<const N: u8>;
    impl<const N: u8> Drop for Guard<N> {
        fn drop(&mut self) {
            LOG.with_borrow_mut(|log| log.push(N));
        }
    }
    #[injectable]
    struct Done;
    fn fail() -> Failed {
        panic!("construction failed")
    }
    #[nject::inject(fail())]
    struct Failed;
    let _: Done = init!(Guard<1>, Guard<2>, Guard<3>);
    assert_eq!(LOG.take(), [3, 2, 1]);
    assert!(
        std::panic::catch_unwind(|| {
            let _: Failed = init!(Guard<1>, Guard<2>, Guard<3>);
        })
        .is_err()
    );
    assert_eq!(LOG.take(), [3, 2, 1]);
}

#[test]
fn concrete_generic_import_is_reused_alongside_a_lazy_field() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    #[injectable]
    #[module]
    struct Module<T>(
        #[inject(CALLS.fetch_add(1, Ordering::SeqCst))] usize,
        #[inject(core::marker::PhantomData)] core::marker::PhantomData<T>,
    );
    #[injectable]
    #[provider]
    struct App(#[import] Module<String>, #[lazy(|| 7)] nject::Lazy<u8>);
    let app: App = init!(Module<String>);
    assert_eq!(app.0.0, 0);
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    assert!(!app.1.is_initialized());
}

#[test]
fn reusing_listed_imports_preserves_explicit_overrides_and_lazy_fields() {
    #[injectable]
    #[module]
    struct Settings(#[inject(1)] u16);
    #[injectable]
    #[module]
    #[export(Settings, Settings(42))]
    struct Override;
    #[injectable]
    #[provider]
    struct App(#[import] Settings, #[lazy(|| 9)] nject::Lazy<u8>);
    let app: App = init!(Settings, Override);
    assert_eq!(app.0.0, 42);
    assert!(!app.1.is_initialized());

    #[injectable]
    #[provider]
    #[provide(Settings, Settings(7))]
    struct Local(#[import] Settings);
    let local: Local = init!(Settings);
    assert_eq!(local.0.0, 7);
}

#[test]
fn a_partial_match_leaves_all_listed_exports_available_for_construction() {
    #[injectable]
    #[module]
    struct Config(#[inject(9)] u32);
    #[injectable]
    #[module]
    struct Other(#[inject(|config: &Config| config.0)] u32);
    #[injectable]
    #[provider]
    struct App(#[import] Config, #[import] Other, #[import] Config);
    let app: App = init!(Config);
    assert_eq!(app.1.0, 9);
}

#[test]
fn a_lifetime_hidden_by_an_alias_still_keeps_the_earlier_module_alive() {
    #[injectable]
    #[module]
    struct Config(
        #[inject(String::from("host"))]
        #[export]
        String,
    );
    #[injectable]
    #[module]
    #[export(&str, self.0.as_str())]
    struct Client<'a>(&'a String);
    type Alias<'a> = Client<'a>;
    init! { let host: &str = Config, Alias; }
    assert_eq!(host, "host");
    #[injectable]
    struct Length(#[inject(|name: &str| name.len())] usize);
    let len: Length = init!(Config, Alias);
    assert_eq!(len.0, 4);
    let len: Length = init!(Config, Client<'_>);
    assert_eq!(len.0, 4);
}

#[test]
fn collection_inputs_in_init_see_the_eager_exports_of_each_occurrence() {
    #[injectable]
    #[module]
    #[export(&u32, &1)]
    struct Module(#[lazy(|| panic!("not ready"))] nject::Lazy<u32>);
    #[injectable]
    struct Values(#[inject(|all: All<&u32>| all.copied().collect())] Vec<u32>);
    let empty: Values = init!();
    assert!(empty.0.is_empty());
    let result: Values = init!(Module, Module);
    assert_eq!(result.0, [1, 1]);
    init! {let borrowed: Values = Module,Module;}
    assert_eq!(borrowed.0, [1, 1]);
}

#[test]
fn listed_owned_imports_are_moved_once_including_repeated_instances() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    #[injectable]
    #[module]
    struct Module(
        #[inject(CALLS.fetch_add(1,Ordering::SeqCst))]
        #[export]
        usize,
    );
    type Alias = Module;
    #[injectable]
    #[provider]
    struct App(#[import] Module, #[import] Alias);
    let app: App = init!(Module, Alias);
    assert_eq!(CALLS.load(Ordering::SeqCst), 2);
    assert_eq!(app.iter::<&usize>().copied().collect::<Vec<_>>(), [0, 1]);
    init! { let other: App = Module, Alias; }
    assert_eq!(other.iter::<&usize>().copied().collect::<Vec<_>>(), [2, 3]);
    assert_eq!(CALLS.load(Ordering::SeqCst), 4);
    #[injectable]
    #[module]
    struct Extra;
    let with_extras: App = init!(Extra, Extra, Extra, Module, Extra, Alias);
    assert_eq!(
        with_extras.iter::<&usize>().copied().collect::<Vec<_>>(),
        [4, 5]
    );
    let incomplete: App = init!(Extra, Extra, Extra, Module);
    assert_eq!(
        incomplete.iter::<&usize>().copied().collect::<Vec<_>>(),
        [7, 8]
    );
}

#[test]
fn listed_imports_are_moved_next_to_fields_built_without_inputs() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    #[injectable]
    #[module]
    struct Module(
        #[inject(CALLS.fetch_add(1, Ordering::SeqCst))]
        #[export]
        usize,
    );
    #[injectable]
    #[provider]
    struct App {
        #[import]
        module: Module,
        #[provide]
        #[inject(5)]
        port: u16,
        #[provide]
        #[inject(|| String::from("host"))]
        host: String,
        #[lazy(|| 9)]
        cache: nject::Lazy<u8>,
    }
    let app: App = init!(Module);
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(app.module.0, 0);
    assert_eq!((app.port, app.host.as_str()), (5, "host"));
    assert!(!app.cache.is_initialized());
}

#[test]
fn repeated_listed_modules_apply_decorators_by_position() {
    #[injectable]
    #[module]
    #[export(u32, 10)]
    struct Base;
    #[injectable]
    #[module]
    #[export(u32, |n:Previous<u32>| n+1)]
    struct Increment;
    type Alias = Increment;
    let n: u32 = init!(Base, Increment, Alias, Increment);
    assert_eq!(n, 13);
}

#[test]
fn init_steps_give_the_export_of_the_last_listed_module() {
    #[injectable]
    #[module]
    #[export(u8, N)]
    struct M<const N: u8>;
    #[injectable]
    #[module]
    struct Empty;

    #[injectable]
    struct Last(u8);
    let Last(last) = init!(M<7>, Empty, M<3>, M<9>);
    assert_eq!(last, 9);
}

#[test]
fn init_without_modules_in_generic_functions_uses_callers_type_and_const_arguments() {
    #[injectable]
    #[module]
    #[export(usize, N)]
    struct M<T, const N: usize>(#[inject(core::marker::PhantomData)] core::marker::PhantomData<T>);
    #[injectable]
    #[provider]
    struct App<T, const N: usize>(#[import] M<T, N>);
    fn make<T, const N: usize>() -> App<T, N> {
        init!()
    }
    fn block<T, const N: usize>() -> App<T, N> {
        init! { let app: App<T, N>; }
        app
    }
    assert_eq!(make::<String, 17>().provide::<usize>(), 17);
    assert_eq!(block::<u8, 23>().provide::<usize>(), 23);
}

#[test]
fn init_with_three_and_five_modules_gives_the_exports_of_all_of_them() {
    #[injectable]
    #[module]
    #[export(u8, 1)]
    struct M1;
    #[injectable]
    #[module]
    #[export(u16, 2)]
    struct M2;
    #[injectable]
    #[module]
    #[export(u32, 3)]
    struct M3;
    #[injectable]
    #[module]
    #[export(u64, 4)]
    struct M4;
    #[injectable]
    #[module]
    #[export(i8, 5)]
    struct M5;
    #[injectable]
    struct Three(u8, u16, u32);
    #[injectable]
    struct Five(u8, u16, u32, u64, i8);

    let three: Three = init!(M1, M2, M3);
    let five: Five = init!(M1, M2, M3, M4, M5);

    assert_eq!((three.0, three.1, three.2), (1, 2, 3));
    assert_eq!((five.0, five.1, five.2, five.3, five.4), (1, 2, 3, 4, 5));
}

#[test]
fn init_block_accepts_elided_lifetimes_and_first_module_can_be_static() {
    #[injectable]
    struct Config(#[inject(5432)] u16);

    #[injectable]
    #[module]
    struct ConfigModule(#[export] Config);

    #[injectable]
    #[module]
    #[export(u16, self.0.0)]
    struct PortModule<'a>(&'a Config);

    #[injectable]
    #[provider]
    struct BorrowingProvider<'a>(#[import] PortModule<'a>);

    init! {
        let borrowing: BorrowingProvider = ConfigModule, PortModule<'_>;
    }
    assert_eq!(borrowing.provide::<u16>(), 5432);

    #[injectable]
    #[module]
    #[export(&'a str, self.0)]
    struct StaticModule<'a>(#[inject("static")] &'a str);

    let value: &'static str = init!(StaticModule<'static>);
    assert_eq!(value, "static");
}

#[test]
fn init_expr_without_modules_should_provide_target() {
    #[derive(Debug, PartialEq)]
    #[injectable]
    struct Dependency(#[inject(42)] i32);

    #[derive(Debug, PartialEq)]
    #[injectable]
    struct Service(Dependency);

    #[injectable]
    #[provider]
    struct Provider;

    let provider: Provider = init!();

    let service: Service = provider.provide();
    assert_eq!(service.0.0, 42);
}

#[test]
fn init_expr_with_single_module_should_provide_target() {
    #[injectable]
    #[module]
    #[export(i32, 42)]
    struct FooModule;

    #[injectable]
    #[provider]
    struct Provider(#[provide(i32, |x| *x)] i32);

    let provider: Provider = init!(FooModule);

    let value: i32 = provider.provide();
    assert_eq!(value, 42);
}

#[test]
fn init_expr_with_two_modules_should_chain_dependencies() {
    #[injectable]
    #[module]
    #[export(i32, 42)]
    struct ExprTwoConfigModule;

    #[injectable]
    #[module]
    #[export(String, |x: i32| format!("value: {}", x))]
    struct ExprTwoFormatModule;

    #[injectable]
    #[provider]
    struct AppProvider(#[provide(String, |x| x.to_owned())] String);

    let provider: AppProvider = init!(ExprTwoConfigModule, ExprTwoFormatModule);

    let greeting: String = provider.provide();
    assert_eq!(greeting, "value: 42");
}

#[test]
fn init_expr_with_two_modules_should_reference_previous_module() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static INIT_COUNT: AtomicUsize = AtomicUsize::new(0);

    fn next_init_id() -> usize {
        INIT_COUNT.fetch_add(1, Ordering::SeqCst)
    }

    #[derive(Debug, PartialEq)]
    #[injectable]
    struct Unique(#[inject(next_init_id())] usize);

    struct StateId(usize);

    #[injectable]
    #[module]
    struct StatefulModule {
        #[export(StateId, |value| StateId(value.0))]
        #[export]
        value: Unique,
    }

    #[injectable]
    #[module]
    #[export(String, |value: StateId| format!("id={}", value.0))]
    struct UsesStatefulModule;

    #[injectable]
    #[provider]
    struct Provider(#[provide(String, |x| x.to_owned())] String);

    let provider: Provider = init!(StatefulModule, UsesStatefulModule);

    let value: String = provider.provide();
    assert_eq!(value, "id=0");
    assert_eq!(INIT_COUNT.load(Ordering::SeqCst), 1);
}

#[test]
fn init_expr_with_three_modules_should_chain_all_dependencies() {
    #[injectable]
    #[module]
    #[export(i32, 100)]
    struct ExprThreeBaseModule;

    #[injectable]
    #[module]
    #[export(u32, |x: i32| x as u32 + 1)]
    struct ExprThreeMiddleModule;

    #[injectable]
    #[module]
    #[export(String, |x: u32| format!("result: {}", x))]
    struct ExprThreeTopModule;

    #[injectable]
    #[provider]
    struct Provider(
        #[import] ExprThreeBaseModule,
        #[import] ExprThreeMiddleModule,
        #[import] ExprThreeTopModule,
    );

    let provider: Provider = init!(
        ExprThreeBaseModule,
        ExprThreeMiddleModule,
        ExprThreeTopModule
    );

    let result: String = provider.provide();
    assert_eq!(result, "result: 101");
}

#[test]
fn init_expr_with_independent_modules_should_work() {
    #[injectable]
    #[module]
    #[export(i32, 10)]
    struct IndepModuleA;

    #[injectable]
    #[module]
    #[export(u32, 20)]
    struct IndepModuleB;

    #[injectable]
    #[provider]
    struct Provider(#[import] IndepModuleA, #[import] IndepModuleB);

    let provider: Provider = init!(IndepModuleA, IndepModuleB);

    let a: i32 = provider.provide();
    let b: u32 = provider.provide();
    assert_eq!(a, 10);
    assert_eq!(b, 20);
}

#[test]
fn init_block_without_modules_should_provide_target() {
    #[derive(Debug, PartialEq)]
    #[injectable]
    struct Dependency(#[inject(99)] i32);

    #[derive(Debug, PartialEq)]
    #[injectable]
    struct Service(Dependency);

    #[injectable]
    #[provider]
    struct Provider;

    init! {
        let provider: Provider;
    }

    let service: Service = provider.provide();
    assert_eq!(service.0.0, 99);
}

#[test]
fn init_block_without_modules_and_without_type_annotation_should_infer_type() {
    #[derive(Debug, PartialEq)]
    #[injectable]
    struct Dependency(#[inject(55)] i32);

    #[derive(Debug, PartialEq)]
    #[injectable]
    struct Service(Dependency);

    #[injectable]
    #[provider]
    struct Provider;

    init! {
        let provider;
    }

    let provider: Provider = provider;
    let service: Service = provider.provide();
    assert_eq!(service.0.0, 55);
}

#[test]
fn init_block_with_mixed_module_and_moduleless_declarations_should_work() {
    #[derive(Debug, PartialEq)]
    #[injectable]
    struct SimpleDependency(#[inject(7)] i32);

    #[derive(Debug, PartialEq)]
    #[injectable]
    struct SimpleService(SimpleDependency);

    #[injectable]
    #[provider]
    struct SimpleProvider;

    #[injectable]
    #[module]
    #[export(i32, 10)]
    struct ModuleProviderModule;

    #[injectable]
    #[provider]
    struct ModuleProvider(#[import] ModuleProviderModule);

    init! {
        let simple: SimpleProvider;
        let with_module: ModuleProvider = ModuleProviderModule;
    }

    let service: SimpleService = simple.provide();
    let value: i32 = with_module.provide();
    assert_eq!(service.0.0, 7);
    assert_eq!(value, 10);
}

#[test]
fn init_block_mut_without_modules_should_allow_mutation() {
    #[derive(Debug, PartialEq)]
    #[injectable]
    struct Service(#[inject(0)] i32);

    #[injectable]
    #[provider]
    struct Provider;

    init! {
        let mut provider: Provider;
    }
    init! {
        let provider2: Provider;
    }
    let before: Service = provider.provide();
    provider = provider2;

    let value: Service = provider.provide();
    assert_eq!(before.0, 0);
    assert_eq!(value.0, 0);
}

#[test]
fn init_block_with_single_module_should_provide_target() {
    #[injectable]
    #[module]
    #[export(i32, 99)]
    struct BlockSingleModule;

    #[injectable]
    #[provider]
    struct Provider(#[import] BlockSingleModule);

    init! {
        let provider: Provider = BlockSingleModule;
    }

    let value: i32 = provider.provide();
    assert_eq!(value, 99);
}

#[test]
fn init_block_with_two_modules_should_chain_dependencies() {
    #[injectable]
    #[module]
    #[export(i32, 7)]
    struct BlockTwoNumModule;

    #[injectable]
    #[module]
    #[export(String, |x: i32| format!("num={}", x))]
    struct BlockTwoFmtModule;

    #[injectable]
    #[provider]
    struct Provider(#[import] BlockTwoNumModule, #[import] BlockTwoFmtModule);

    init! {
        let provider: Provider = BlockTwoNumModule, BlockTwoFmtModule;
    }

    let s: String = provider.provide();
    assert_eq!(s, "num=7");
}

#[test]
fn init_block_without_type_annotation_should_infer_type() {
    #[injectable]
    #[module]
    #[export(i32, 55)]
    struct InferModule;

    #[injectable]
    #[provider]
    struct Provider(#[import] InferModule);

    init! {
        let provider: Provider = InferModule;
    }

    let value: i32 = provider.provide();
    assert_eq!(value, 55);
}

#[test]
fn init_block_mut_should_allow_mutation() {
    #[injectable]
    #[module]
    #[export(i32, 1)]
    struct MutModule;

    #[injectable]
    #[provider]
    struct Provider(#[import] MutModule);

    init! {
        let mut provider: Provider = MutModule;
    }
    let value: i32 = provider.provide();
    assert_eq!(value, 1);
    // Re-assign to prove mutability
    init! {
        let provider2: Provider = MutModule;
    }
    provider = provider2;
    let value2: i32 = provider.provide();
    assert_eq!(value2, 1);
}

#[test]
fn init_block_with_field_export_borrowing_should_work() {
    // Field-level #[export] produces &'prov T references, which borrow
    // from the intermediate provider. The block form keeps the
    // intermediates alive in the enclosing scope.

    #[derive(Debug, PartialEq)]
    #[injectable]
    struct InternalDep(#[inject(123)] i32);

    #[derive(Debug, PartialEq)]
    #[injectable]
    pub struct Facade<'a>(&'a InternalDep);

    #[injectable]
    #[module]
    struct DepModule {
        #[export]
        hidden: InternalDep,
    }

    #[injectable]
    #[provider]
    struct Provider(#[import] DepModule);

    init! {
        let provider: Provider = DepModule;
    }

    let facade: Facade = provider.provide();
    assert_eq!(facade.0.0, 123);
}

#[test]
fn init_block_with_cross_module_borrowing_should_work() {
    // Module A exports a field (reference).
    // Module B depends on Module A's export.
    // The block form keeps Module A's intermediate provider alive
    // so the references remain valid.

    #[derive(Debug, PartialEq)]
    #[injectable]
    struct CrossConfig(#[inject(42)] i32);

    #[injectable]
    #[module]
    struct CrossConfigModule {
        #[export]
        config: CrossConfig,
    }

    #[derive(Debug, PartialEq)]
    #[injectable]
    struct CrossService<'a>(&'a CrossConfig);

    #[injectable]
    #[module]
    struct CrossServiceModule<'a> {
        #[export]
        svc: CrossService<'a>,
    }

    #[injectable]
    #[provider]
    struct AppProvider<'a>(
        #[import] CrossConfigModule,
        #[import] CrossServiceModule<'a>,
    );

    init! {
        let provider: AppProvider<'_> = CrossConfigModule, CrossServiceModule<'a>;
    }

    let svc: CrossService = provider.provide();
    assert_eq!(svc.0.0, 42);
}

#[test]
fn init_block_with_multiple_declarations_should_work() {
    #[injectable]
    #[module]
    #[export(i32, 10)]
    struct AlphaModule;

    #[injectable]
    #[module]
    #[export(u32, 20)]
    struct BetaModule;

    #[injectable]
    #[provider]
    struct AlphaProvider(#[import] AlphaModule);

    #[injectable]
    #[provider]
    struct BetaProvider(#[import] BetaModule);

    init! {
        let alpha: AlphaProvider = AlphaModule;
        let beta: BetaProvider = BetaModule;
    }

    let a: i32 = alpha.provide();
    let b: u32 = beta.provide();
    assert_eq!(a, 10);
    assert_eq!(b, 20);
}

#[test]
fn init_block_with_multiple_chained_declarations_should_work() {
    // Multiple declarations where each has its own dependency chain.

    #[injectable]
    #[module]
    #[export(i32, 10)]
    struct MultiChainNumModule;

    #[injectable]
    #[module]
    #[export(String, |x: i32| format!("n={}", x))]
    struct MultiChainFmtModule;

    #[injectable]
    #[module]
    #[export(u64, 999)]
    struct MultiChainIdModule;

    #[injectable]
    #[provider]
    struct FmtProvider(#[import] MultiChainNumModule, #[import] MultiChainFmtModule);

    #[injectable]
    #[provider]
    struct IdProvider(#[import] MultiChainIdModule);

    init! {
        let fmt_prov: FmtProvider = MultiChainNumModule, MultiChainFmtModule;
        let id_prov: IdProvider = MultiChainIdModule;
    }

    let s: String = fmt_prov.provide();
    let id: u64 = id_prov.provide();
    assert_eq!(s, "n=10");
    assert_eq!(id, 999);
}

#[test]
fn init_block_with_multiple_declarations_and_borrowing_should_work() {
    // Multiple declarations where one uses field-level exports (borrowing).

    #[derive(Debug, PartialEq)]
    #[injectable]
    struct DbPool(#[inject(5)] i32);

    #[injectable]
    #[module]
    struct DbModule {
        #[export]
        pool: DbPool,
    }

    #[derive(Debug, PartialEq)]
    #[injectable]
    struct Repo<'a>(&'a DbPool);

    #[injectable]
    #[provider]
    struct DbProvider(#[import] DbModule);

    #[injectable]
    #[module]
    #[export(u16, 8080)]
    struct HttpModule;

    #[injectable]
    #[provider]
    struct HttpProvider(#[import] HttpModule);

    init! {
        let db: DbProvider = DbModule;
        let http: HttpProvider = HttpModule;
    }

    let repo: Repo = db.provide();
    let port: u16 = http.provide();
    assert_eq!(repo.0.0, 5);
    assert_eq!(port, 8080);
}

#[test]
fn init_block_with_three_module_chain_should_work() {
    // Single declaration with three modules forming a dependency chain:
    // BaseModule exports i32 → MiddleModule uses i32 to export u64 → TopModule uses u64 to export String

    #[injectable]
    #[module]
    #[export(i32, 100)]
    struct BlockThreeBaseModule;

    #[injectable]
    #[module]
    #[export(u64, |x: i32| x as u64 * 3)]
    struct BlockThreeMiddleModule;

    #[injectable]
    #[module]
    #[export(String, |x: u64| format!("final={}", x))]
    struct BlockThreeTopModule;

    #[injectable]
    #[provider]
    struct FullProvider(
        #[import] BlockThreeBaseModule,
        #[import] BlockThreeMiddleModule,
        #[import] BlockThreeTopModule,
    );

    init! {
        let provider: FullProvider = BlockThreeBaseModule, BlockThreeMiddleModule, BlockThreeTopModule;
    }

    let i: i32 = provider.provide();
    let u: u64 = provider.provide();
    let s: String = provider.provide();
    assert_eq!(i, 100);
    assert_eq!(u, 300);
    assert_eq!(s, "final=300");
}

#[test]
fn init_block_with_field_exports_and_three_modules_should_work() {
    // Three modules using field-level exports (references) in a chain.

    #[derive(Debug, PartialEq)]
    #[injectable]
    struct FieldThreeConfig(#[inject(7)] i32);

    #[injectable]
    #[module]
    struct FieldThreeConfigModule {
        #[export]
        cfg: FieldThreeConfig,
    }

    #[derive(Debug, PartialEq)]
    #[injectable]
    struct FieldThreeCache<'a>(#[inject(99)] i32, &'a FieldThreeConfig);

    #[injectable]
    #[module]
    struct FieldThreeCacheModule<'a> {
        #[export]
        cache: FieldThreeCache<'a>,
    }

    #[derive(Debug, PartialEq)]
    #[injectable]
    struct FieldThreeHandler<'a>(&'a FieldThreeConfig, &'a FieldThreeCache<'a>);

    #[injectable]
    #[provider]
    struct AppProvider<'a>(
        #[import] FieldThreeConfigModule,
        #[import] FieldThreeCacheModule<'a>,
    );

    init! {
        let provider: AppProvider<'_> = FieldThreeConfigModule, FieldThreeCacheModule<'a>;
    }

    let cfg: &FieldThreeConfig = provider.provide();
    let cache: &FieldThreeCache = provider.provide();
    let handler: FieldThreeHandler = provider.provide();
    assert_eq!(cfg.0, 7);
    assert_eq!(cache.0, 99);
    assert_eq!(handler.0.0, 7);
    assert_eq!(handler.1.0, 99);
}

#[test]
fn init_block_paren_syntax_should_still_work() {
    // The old paren syntax `init!(let name = ...)` should still work
    #[injectable]
    #[module]
    #[export(i32, 77)]
    struct ParenModule;

    #[injectable]
    #[provider]
    struct Provider(#[import] ParenModule);

    init!(let provider: Provider = ParenModule);

    let value: i32 = provider.provide();
    assert_eq!(value, 77);
}

#[test]
fn init_block_redeclaring_a_variable_in_the_same_scope_should_shadow_it() {
    #[injectable]
    #[module]
    #[export(i32, 1)]
    struct FirstModule;

    #[injectable]
    #[module]
    #[export(i32, 2)]
    struct SecondModule;

    #[injectable]
    #[provider]
    struct FirstProvider(#[import] FirstModule);

    #[injectable]
    #[provider]
    struct SecondProvider(#[import] SecondModule);

    init! {
        let provider: FirstProvider = FirstModule;
    }
    let first: i32 = provider.provide();
    init! {
        let provider: SecondProvider = SecondModule;
    }
    let second: i32 = provider.provide();
    assert_eq!((first, second), (1, 2));
}

#[test]
fn init_block_with_borrowing_module_before_the_last_one_should_work() {
    #[injectable]
    struct MiddleConfig(#[inject(5432)] u16);

    #[injectable]
    #[module]
    struct MiddleConfigModule {
        #[export]
        config: MiddleConfig,
    }

    #[injectable]
    #[module]
    #[export(u16, self.0.0)]
    struct MiddlePortModule<'a>(&'a MiddleConfig);

    #[injectable]
    #[module]
    #[export(String, |port: u16| format!("localhost:{port}"))]
    struct MiddleUrlModule;

    #[injectable]
    #[provider]
    struct AppProvider<'a>(#[import] MiddlePortModule<'a>, #[import] MiddleUrlModule);

    init! {
        let provider: AppProvider = MiddleConfigModule, MiddlePortModule<'a>, MiddleUrlModule;
    }
    assert_eq!(provider.provide::<String>(), "localhost:5432");
}

#[test]
fn init_block_should_create_the_target_from_the_exports_of_the_last_module() {
    #[injectable]
    #[module]
    #[export(u16, 5432)]
    struct LastPortModule;

    #[injectable]
    struct LastService(u16);

    #[injectable]
    #[provider]
    struct Provider(#[import] LastPortModule, LastService);

    let expr: Provider = init!(LastPortModule);
    init! {
        let block: Provider = LastPortModule;
    }
    assert_eq!(expr.1.0, 5432);
    assert_eq!(block.1.0, 5432);
}

#[test]
fn init_block_with_raw_identifier_should_declare_it() {
    #[injectable]
    #[provider]
    struct Provider(#[inject(1)] i32);

    init! {
        let r#type: Provider;
    }
    assert_eq!(r#type.0, 1);
}
#[test]
fn init_chain_can_borrow_modules_with_implicit_and_explicit_self_exports() {
    #[injectable]
    #[module]
    #[export(&'prov Self, &OTHER)]
    #[export(u16, u16::from(self.0))]
    struct Explicit(#[inject(21)] u8);
    static OTHER: Explicit = Explicit(5);
    #[injectable]
    #[module]
    struct Implicit(#[inject(2)] u8);
    #[injectable]
    #[module]
    #[export(u8, self.0)]
    struct Product(#[inject(|a: &'prov Explicit, b: &'prov Implicit| a.0 * b.0)] u8);

    #[injectable]
    struct Values(u8, u16);
    init! { let values: Values = Explicit, Implicit, Product; }
    assert_eq!(values.0, 10); // The explicit `&Self` export is honored.
    assert_eq!(values.1, 21); // The chain still imports the original module.
}

#[test]
fn init_can_list_a_module_with_the_helper_name_and_a_static_function_argument() {
    use core::marker::PhantomData;
    #[injectable]
    #[module]
    #[export(u8, 42)]
    struct ModulesListedInInit<T>(#[inject(PhantomData)] PhantomData<T>);

    let value: u8 = init!(ModulesListedInInit<fn(&'static str)>);
    assert_eq!(value, 42);
    init! { let block: u8 = ModulesListedInInit<fn(&'static str)>; }
    assert_eq!(block, 42);
}

#[test]
fn init_block_with_higher_ranked_lifetime_before_free_lifetime_should_work() {
    use core::marker::PhantomData;

    #[injectable]
    #[module]
    struct BaseModule;

    #[injectable]
    #[module]
    #[export(u8, 42)]
    struct HigherRankedModule<F, T>(#[inject(PhantomData)] PhantomData<F>, #[allow(dead_code)] T);

    #[injectable]
    #[provider]
    struct Provider<'b>(#[import] HigherRankedModule<for<'a> fn(&'a str), &'b BaseModule>);

    init! {
        let provider: Provider = BaseModule, HigherRankedModule<for<'a> fn(&'a str), &'b BaseModule>;
    }
    assert_eq!(provider.provide::<u8>(), 42);
}

#[test]
fn init_should_list_modules_through_type_aliases_and_from_other_crates() {
    use core::marker::PhantomData;
    use nject_test_external::api::{ConfigModule as ExternalModule, Token};

    #[injectable]
    #[module]
    #[export(u16, 5432)]
    struct ConfigModule<T>(#[inject(PhantomData)] PhantomData<T>);
    type Config = ConfigModule<u8>;
    type External = ExternalModule;

    struct Pool {
        port: u16,
        token: u8,
    }

    #[injectable]
    #[module]
    struct PoolModule<'a> {
        // Listed modules are provided by reference, aliases included.
        config: &'a Config,
        external: &'a External,
        #[inject(|port: u16, token: Token| Pool { port, token: token.0 })]
        #[export]
        pool: Pool,
    }

    #[injectable]
    #[provider]
    struct Provider<'a>(#[import] PoolModule<'a>);

    init! {
        let provider: Provider = Config, External, PoolModule<'a>;
    }
    let pool = provider.provide::<&Pool>();
    let module = &provider.0;
    // The `u16` of the last listed module wins.
    assert_eq!((pool.port, pool.token), (2, 3));
    assert_eq!(module.config.0, PhantomData);
    let _: &External = module.external;
}
