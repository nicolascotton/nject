use nject::{Lazy, LazyLock, init, injectable, module, provider};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug, PartialEq)]
struct Db(i32);

#[derive(Debug, PartialEq)]
struct Config(i32);

#[derive(Debug, PartialEq)]
struct Repo(i32);

#[test]
fn lazy_fields_should_be_created_on_the_first_provide_then_cached() {
    // Given
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    #[injectable]
    #[provider]
    struct Provider {
        #[lazy(|| {
            CALLS.fetch_add(1, Ordering::SeqCst);
            Db(7)
        })]
        db: Lazy<Db>,
    }
    let provider: Provider = init!();
    assert!(!provider.db.is_initialized());
    // When
    let first: &Db = provider.provide();
    let second: &Db = provider.provide();
    // Then
    assert_eq!(first, &Db(7));
    assert!(std::ptr::eq(first, second));
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(provider.db.get(), Some(&Db(7)));
}

#[test]
fn lazy_factory_inputs_should_be_resolved_once_on_the_first_provide() {
    // Given
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    fn port() -> i32 {
        CALLS.fetch_add(1, Ordering::SeqCst);
        41
    }
    #[provider]
    #[provide(i32, port())]
    struct Provider {
        #[lazy(|port: i32| Db(port + 1))]
        db: Lazy<Db>,
    }
    let provider = Provider { db: Lazy::uninit() };
    // When
    let first: &Db = provider.provide();
    let second: &Db = provider.provide();
    // Then
    assert_eq!((first, second), (&Db(42), &Db(42)));
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
}

#[test]
fn bare_lazy_fields_should_inject_their_value_on_the_first_provide() {
    // Given
    #[injectable]
    struct Injected(#[inject(9)] i32);
    #[provider]
    #[provide(Db, Db(3))]
    struct Provider {
        #[lazy]
        db: Lazy<Db>,
        #[lazy]
        injected: Lazy<Injected>,
    }
    let provider = Provider {
        db: Lazy::uninit(),
        injected: Lazy::uninit(),
    };
    // When
    let (db, injected) = (provider.provide::<&Db>(), provider.provide::<&Injected>());
    // Then
    assert_eq!((db, injected.0), (&Db(3), 9));
}

#[test]
fn a_lazy_factory_input_of_its_type_should_get_the_source_before_it() {
    // Given
    #[provider]
    #[provide(&'prov Db, &Db(10))]
    struct Provider {
        #[lazy(|db: &Db| Db(db.0 + 5))]
        db: Lazy<Db>,
    }
    let provider = Provider { db: Lazy::uninit() };
    // When
    let db: &Db = provider.provide();
    // Then
    assert_eq!(db, &Db(15));
}

#[test]
fn lazy_factories_should_get_the_provider_as_self() {
    // Given
    #[provider]
    #[provide(u32, 4)]
    struct Provider {
        #[provide]
        config: Config,
        bias: i32,
        #[lazy(|config: &Config| Db(config.0 + self.bias + self.provide::<u32>() as i32))]
        db: Lazy<Db>,
    }
    let provider = Provider {
        config: Config(20),
        bias: 3,
        db: Lazy::uninit(),
    };
    // When
    let db: &Db = provider.provide();
    // Then
    assert_eq!(db, &Db(27));
}

#[test]
fn iterating_should_create_a_lazy_value_only_when_it_is_reached() {
    // Given
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    #[provider]
    struct Provider {
        #[provide]
        first: &'static Db,
        #[lazy(|| {
            CALLS.fetch_add(1, Ordering::SeqCst);
            Db(2)
        })]
        db: Lazy<Db>,
    }
    let provider = Provider {
        first: &Db(1),
        db: Lazy::uninit(),
    };
    // When
    let first = provider.iter::<&Db>().next().map(|db| db.0);
    let calls_after_first = CALLS.load(Ordering::SeqCst);
    let all = provider.iter::<&Db>().map(|db| db.0).collect::<Vec<_>>();
    // Then
    assert_eq!((first, calls_after_first), (Some(1), 0));
    assert_eq!(all, [1, 2]);
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
}

#[test]
fn scopes_should_give_the_lazy_values_of_their_provider() {
    // Given
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    #[injectable]
    #[provider]
    #[scope(#[arg] u8)]
    struct Provider {
        #[lazy(|| {
            CALLS.fetch_add(1, Ordering::SeqCst);
            Db(5)
        })]
        db: Lazy<Db>,
    }
    let provider: Provider = init!();
    // When
    let scope = provider.scope(3);
    let from_scope: &Db = scope.provide();
    let from_provider: &Db = provider.provide();
    // Then
    assert!(std::ptr::eq(from_scope, from_provider));
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
}

#[test]
fn lazy_values_should_be_created_from_the_provider_whatever_requests_them_first() {
    // Given
    #[injectable]
    #[provider]
    #[scope(#[provide(Config, |config| Config(config.0))] #[inject(Config(99))] Config)]
    struct Provider {
        #[provide(Config, |config| Config(config.0))]
        #[inject(Config(1))]
        config: Config,
        #[lazy(|config: Config| Db(config.0))]
        db: Lazy<Db>,
    }
    // A `#[provide]` body requesting the lazy value: for its own type, it gets the sources before
    // it (`Config(10)`), and the lazy value the last one (`Config(1)`).
    #[injectable]
    #[provider]
    #[provide(Config, Config(10))]
    #[provide(Config, Config(self.provide::<&Db>().0 + 1))]
    struct ViewProvider {
        #[provide(Config, |config| Config(config.0))]
        #[inject(Config(1))]
        config: Config,
        #[lazy(|config: Config| Db(config.0))]
        db: Lazy<Db>,
    }
    let (provider, view_provider): (Provider, ViewProvider) = (init!(), init!());
    // When
    let from_scope = provider.scope().provide::<&Db>().0;
    let from_view = view_provider.iter::<Config>().nth(1).map(|config| config.0);
    // Then
    assert_eq!(from_scope, 1);
    assert_eq!(provider.provide::<&Db>(), &Db(1));
    assert_eq!(from_view, Some(2));
    assert_eq!(view_provider.provide::<&Db>(), &Db(1));
}

#[test]
fn lazy_scope_fields_should_be_created_on_the_first_provide_from_the_scope() {
    // Given
    struct Work(u8);
    struct Handler<'a>(&'a Work);
    #[provider]
    #[scope(#[lazy(|| Db(6))] Lazy<Db>)]
    #[scope(work: #[arg] &'scope Work)]
    #[scope(work: #[lazy(|work: &'scope Work| Handler(work))] Lazy<Handler<'scope>>)]
    struct Provider;
    let work = Work(4);
    // When
    let scope = Provider.scope();
    let work_scope = Provider.work_scope(&work);
    // Then
    assert!(std::ptr::eq(scope.provide::<&Db>(), scope.provide::<&Db>()));
    assert_eq!(scope.provide::<&Db>(), &Db(6));
    assert!(std::ptr::eq(work_scope.provide::<&Handler>().0, &work));
    assert_eq!(work_scope.provide::<&Handler>().0.0, 4);
}

#[test]
fn a_panicking_lazy_factory_should_leave_the_value_uncreated_for_the_next_provide() {
    // Given
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    #[provider]
    struct Provider {
        #[lazy(|| {
            if CALLS.fetch_add(1, Ordering::SeqCst) == 0 {
                panic!("factory failed");
            }
            Db(2)
        })]
        db: Lazy<Db>,
    }
    let provider = Provider { db: Lazy::uninit() };
    // When
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = provider.provide::<&Db>();
    }));
    assert!(!provider.db.is_initialized());
    let db: &Db = provider.provide();
    // Then
    assert!(failed.is_err());
    assert_eq!(db, &Db(2));
    assert_eq!(CALLS.load(Ordering::SeqCst), 2);
}

#[test]
fn lazy_fields_should_work_on_generic_providers_and_providers_with_lifetimes() {
    // Given
    #[derive(Debug, PartialEq)]
    struct Wrapper<T>(T);
    struct Handler<'a>(&'a Config);
    #[provider]
    struct Generic<T: Clone> {
        #[provide]
        value: T,
        #[lazy(|value: &T| Wrapper(value.clone()))]
        wrapper: Lazy<Wrapper<T>>,
    }
    #[provider]
    struct Borrowing<'a> {
        #[provide]
        config: &'a Config,
        #[lazy(|config: &'a Config| Handler(config))]
        handler: Lazy<Handler<'a>>,
    }
    let config = Config(6);
    let generic = Generic {
        value: 7u32,
        wrapper: Lazy::uninit(),
    };
    let borrowing = Borrowing {
        config: &config,
        handler: Lazy::uninit(),
    };
    // When
    let (wrapper, handler) = (
        generic.provide::<&Wrapper<u32>>(),
        borrowing.provide::<&Handler>(),
    );
    // Then
    assert_eq!(wrapper, &Wrapper(7));
    assert!(std::ptr::eq(handler.0, &config));
}

#[test]
fn lazy_factory_inputs_should_be_resolved_when_they_name_associated_types() {
    // Given
    trait Message {
        type Plain;
    }
    struct Created;
    impl Message for Created {
        type Plain = i32;
    }
    #[injectable]
    #[module]
    struct DbModule {
        #[lazy(|n: <Created as Message>::Plain| Db(n))]
        db: Lazy<Db>,
    }
    #[injectable]
    #[provider]
    #[provide(i32, 8)]
    struct Provider {
        #[import]
        module: DbModule,
        #[lazy(|n: <Created as Message>::Plain| Repo(n))]
        repo: Lazy<Repo>,
    }
    let provider: Provider = init!();
    // When
    let (db, repo) = (provider.provide::<&Db>(), provider.provide::<&Repo>());
    // Then
    assert_eq!((db, repo), (&Db(8), &Repo(8)));
}

#[test]
fn lazy_works_whatever_the_order_of_the_provider_and_injectable_attributes() {
    // Given
    #[provider]
    #[injectable]
    struct Provider {
        #[lazy(|| Db(15))]
        db: Lazy<Db>,
    }
    let provider: Provider = init!();
    // When
    let db: &Db = provider.provide();
    // Then
    assert_eq!(db, &Db(15));
}

#[test]
fn lazy_should_create_cache_and_drop_its_value_when_used_directly() {
    // Given
    static DROPPED: AtomicUsize = AtomicUsize::new(0);
    #[derive(Debug)]
    struct Counted;
    impl Drop for Counted {
        fn drop(&mut self) {
            DROPPED.fetch_add(1, Ordering::SeqCst);
        }
    }
    let lazy: Lazy<Counted> = Lazy::default();
    let uncreated = (lazy.get().is_none(), format!("{lazy:?}"));
    // When
    let value = lazy.get_or_init(|| Counted);
    let again = lazy.get_or_init(|| unreachable!());
    // Then
    assert_eq!(uncreated, (true, "Lazy(<uninit>)".to_owned()));
    assert!(std::ptr::eq(value, again));
    assert_eq!(format!("{lazy:?}"), "Lazy(Counted)");
    assert_eq!(Lazy::from(3).get(), Some(&3));
    drop((lazy, Lazy::initialized(Counted), Lazy::<Counted>::uninit()));
    assert_eq!(DROPPED.load(Ordering::SeqCst), 2);
}

#[test]
fn module_lazy_fields_should_export_their_value_created_on_the_first_request() {
    // Given
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    #[injectable]
    #[module]
    struct DbModule {
        #[inject(8)]
        bias: i32,
        #[lazy(|port: u32| {
            CALLS.fetch_add(1, Ordering::SeqCst);
            Db(port as i32 + self.bias)
        })]
        db: Lazy<Db>,
    }
    #[injectable]
    #[provider]
    #[provide(u32, 12)]
    struct Provider {
        #[import]
        module: DbModule,
    }
    let provider: Provider = init!();
    assert_eq!(CALLS.load(Ordering::SeqCst), 0);
    // When
    let first: &Db = provider.provide();
    let second: &Db = provider.provide();
    // Then
    assert_eq!(first, &Db(20));
    assert!(std::ptr::eq(first, second));
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(provider.module.db.get(), Some(&Db(20)));
}

#[test]
fn bare_module_lazy_fields_should_get_the_export_before_them() {
    // Given
    #[injectable]
    #[module]
    #[export(Db, Db(3))]
    struct DbModule {
        #[lazy]
        db: Lazy<Db>,
    }
    #[injectable]
    #[provider]
    struct Provider {
        #[import]
        module: DbModule,
    }
    let provider: Provider = init!();
    // When
    let db: &Db = provider.provide();
    // Then
    assert_eq!(db, &Db(3));
}

#[test]
fn iterating_should_create_a_module_lazy_value_once() {
    // Given
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    #[module]
    struct DbModule {
        #[lazy(|| {
            CALLS.fetch_add(1, Ordering::SeqCst);
            Db(2)
        })]
        db: Lazy<Db>,
    }
    #[provider]
    struct Provider {
        #[provide]
        first: &'static Db,
        #[import]
        module: DbModule,
    }
    let provider = Provider {
        first: &Db(1),
        module: DbModule { db: Lazy::uninit() },
    };
    // When
    let values = provider.iter::<&Db>().map(|db| db.0).collect::<Vec<_>>();
    let again = provider.iter::<&Db>().map(|db| db.0).collect::<Vec<_>>();
    // Then
    assert_eq!((values, again), (vec![2, 1], vec![2, 1]));
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
}

#[test]
fn generic_module_lazy_fields_should_export_their_value() {
    // Given
    #[derive(Debug, PartialEq)]
    struct Wrapper<T>(T);
    #[injectable]
    #[module]
    struct WrapperModule<T: Clone> {
        #[lazy(|value: &T| Wrapper(value.clone()))]
        wrapper: Lazy<Wrapper<T>>,
    }
    #[injectable]
    #[provider]
    struct Provider {
        #[inject(7)]
        #[provide]
        value: u32,
        #[import]
        module: WrapperModule<u32>,
    }
    let provider: Provider = init!();
    // When
    let first: &Wrapper<u32> = provider.provide();
    let second: &Wrapper<u32> = provider.provide();
    // Then
    assert_eq!(first, &Wrapper(7));
    assert!(std::ptr::eq(first, second));
}

#[test]
fn module_lazy_values_should_be_created_from_the_provider_owning_the_module() {
    // Given
    #[injectable]
    #[module]
    struct DbModule {
        #[lazy(|config: Config| Db(config.0))]
        db: Lazy<Db>,
    }
    #[injectable]
    #[module]
    struct RepoModule {
        #[lazy(|config: &Config| Repo(config.0))]
        repo: Lazy<Repo>,
    }
    // The provider's module, requested first by a scope, or by a `#[provide]` body, which gets the
    // sources before it for its own type; the scope's module, created from the scope.
    #[injectable]
    #[provider]
    #[provide(Config, Config(10))]
    #[provide(Config, Config(self.provide::<&Db>().0 + 1))]
    #[scope(#[provide(Config, |config| Config(config.0))] #[inject(Config(99))] Config)]
    #[scope(#[import] RepoModule)]
    struct Provider {
        #[provide(Config, |config| Config(config.0))]
        #[inject(Config(1))]
        config: Config,
        #[import]
        module: DbModule,
    }
    let (provider, other): (Provider, Provider) = (init!(), init!());
    // When
    let scope = provider.scope();
    let from_scope = scope.provide::<&Db>().0;
    let from_view = other.iter::<Config>().nth(1).map(|config| config.0);
    // Then
    assert_eq!((from_scope, provider.provide::<&Db>().0), (1, 1));
    assert_eq!((from_view, other.provide::<&Db>().0), (Some(2), 1));
    assert_eq!(scope.provide::<&Repo>(), &Repo(99));
}

#[test]
fn fields_created_after_an_import_should_not_get_its_lazy_exports() {
    // Given
    #[injectable]
    #[module]
    #[export(&'prov Db, &self.eager)]
    struct DbModule {
        #[inject(Db(1))]
        eager: Db,
        #[lazy(|| Db(2))]
        db: Lazy<Db>,
    }
    #[injectable]
    #[provider]
    struct Provider {
        #[import]
        module: DbModule,
        #[inject(|db: &Db| Repo(db.0))]
        repo: Repo,
    }
    // Created by `init!` from the listed module.
    #[injectable]
    #[module]
    struct RepoModule {
        #[inject(|db: &Db| Repo(db.0))]
        #[export]
        repo: Repo,
    }
    #[injectable]
    #[provider]
    struct Listed {
        #[import]
        db: DbModule,
        #[import]
        repo: RepoModule,
    }
    // When
    let provider: Provider = init!();
    let listed: Listed = init!(DbModule, RepoModule);
    // Then
    assert_eq!(provider.repo, Repo(1));
    assert!(!provider.module.db.is_initialized());
    assert_eq!(provider.provide::<&Db>(), &Db(2));
    assert_eq!(listed.provide::<&Repo>(), &Repo(1));
    assert!(!listed.db.db.is_initialized());
}

#[test]
fn fields_created_after_a_lazy_field_should_not_get_its_value() {
    // Given
    #[injectable]
    struct Injected(#[inject(9)] i32);
    #[injectable]
    #[provider]
    struct Provider {
        #[lazy(|| Injected(7))]
        injected: Lazy<Injected>,
        #[inject(|injected: Injected| Repo(injected.0))]
        repo: Repo,
    }
    // When
    let provider: Provider = init!();
    // Then
    assert_eq!(provider.repo, Repo(9));
    assert_eq!(provider.provide::<&Injected>().0, 7);
}

#[test]
fn lazy_fields_should_request_each_other_whatever_their_order() {
    // Given
    #[provider]
    #[provide(i32, 3)]
    #[provide(u8, self.provide::<&Repo>().0 as u8)]
    struct Provider {
        #[lazy(|db: &Db| Repo(db.0 * 10))]
        repo: Lazy<Repo>,
        #[lazy(|n: i32| Db(n))]
        db: Lazy<Db>,
    }
    let provider = Provider {
        repo: Lazy::uninit(),
        db: Lazy::uninit(),
    };
    // When
    let from_body = provider.provide::<u8>();
    // Then
    assert_eq!(from_body, 30);
    assert_eq!(provider.provide::<&Db>(), &Db(3));
}

#[test]
fn lazy_factories_should_request_with_self_what_bodies_using_self_give() {
    // Given
    #[provider]
    #[provide(i32, 1)]
    #[provide(Config, Config(self.provide::<i32>() + 1))]
    struct Provider {
        #[lazy(|| Db(self.provide::<Config>().0))]
        db: Lazy<Db>,
    }
    let provider = Provider { db: Lazy::uninit() };
    // When
    let db: &Db = provider.provide();
    // Then
    assert_eq!(db, &Db(2));
}

#[test]
fn scopes_should_forward_generic_borrowed_and_self_typed_root_caches() {
    struct Handler<'a>(&'a Config);
    struct Service<P>(std::marker::PhantomData<P>);

    #[provider]
    #[scope(#[arg] u8)]
    struct Root<'a, T: Default> {
        config: &'a Config,
        #[lazy(T::default())]
        value: Lazy<T>,
        #[lazy(Handler(self.config))]
        handler: Lazy<Handler<'a>>,
        #[lazy(Service(std::marker::PhantomData))]
        service: Lazy<Service<Self>>,
    }

    let config = Config(1);
    let root = Root::<usize> {
        config: &config,
        value: Lazy::uninit(),
        handler: Lazy::uninit(),
        service: Lazy::uninit(),
    };
    let scope = root.scope(0);
    assert!(std::ptr::eq(
        scope.provide::<&usize>(),
        root.provide::<&usize>()
    ));
    assert!(std::ptr::eq(scope.provide::<&Handler>().0, &config));
    let service: &Service<Root<usize>> = scope.iter().next().unwrap();
    assert!(std::ptr::eq(
        service,
        root.provide::<&Service<Root<usize>>>()
    ));
}

#[test]
fn direct_and_view_requests_should_use_the_same_factory_static() {
    #[injectable]
    #[provider]
    #[provide(i32, self.provide::<&Db>().0)]
    struct Root {
        #[lazy(|| {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            Db(NEXT.fetch_add(1, Ordering::SeqCst) as i32)
        })]
        db: Lazy<Db>,
    }

    let (first, second): (Root, Root) = (init!(), init!());
    assert_eq!(first.provide::<&Db>(), &Db(0));
    assert_eq!(second.provide::<i32>(), 1);
    assert_eq!(second.provide::<&Db>(), &Db(1));
}

#[test]
fn lazy_inputs_can_reach_earlier_bodies_using_self_through_providers_and_modules() {
    #[injectable]
    #[module]
    struct RepoModule(#[lazy(|db: &Db| Repo(db.0 + 1))] Lazy<Repo>);

    #[injectable]
    #[provider]
    #[provide(u8, 2)]
    #[provide(Config, Config(i32::from(self.provide::<u8>())))]
    struct Root {
        #[import]
        module: RepoModule,
        #[lazy(|config: Config| Db(config.0 + i32::from(self.provide::<u8>())))]
        db: Lazy<Db>,
        #[lazy(|db: &Db| db.0 as u32)]
        id: Lazy<u32>,
        #[lazy(|| self.provide::<&Repo>().0 + *self.provide::<&u32>() as i32)]
        sum: Lazy<i32>,
    }

    let root: Root = init!();
    assert_eq!(root.provide::<&i32>(), &9);
    let other: Root = init!();
    assert_eq!(other.provide::<&u32>(), &4);
    assert_eq!(other.provide::<&Repo>(), &Repo(5));
}

#[test]
fn module_factory_bindings_and_import_names_should_not_shadow_generated_names() {
    #[module]
    struct NjectModule<T>(
        #[export] T,
        #[lazy(|provider: &Config, port: i32| Db(provider.0 + port))] Lazy<Db>,
    );
    #[module]
    struct Other;
    #[provider]
    #[provide(i32, 3)]
    #[scope(#[arg] #[import] Other)]
    struct Root<T>(#[import] NjectModule<T>);

    let root = Root(NjectModule(Config(2), Lazy::uninit()));
    assert_eq!(root.scope(Other).provide::<&Db>(), &Db(5));
}

#[test]
fn modules_with_self_contained_lazy_factories_can_be_borrowed() {
    #[module]
    struct Shared(Config, #[lazy(|| Db(self.0.0))] Lazy<Db>);
    type Borrowed<'a> = &'a Shared;
    #[provider]
    struct Root<'a>(#[import] &'a Shared);
    #[provider]
    #[scope(#[arg] #[import] Borrowed<'scope>)]
    struct Other;

    let module = Shared(Config(9), Lazy::uninit());
    let root = Root(&module);
    let scope = Other.scope(&module);
    let db = scope.provide::<&Db>();
    assert_eq!(db, &Db(9));
    assert!(std::ptr::eq(db, root.provide::<&Db>()));
}

#[test]
fn lazy_lock_fields_should_be_created_once_by_concurrent_first_requests() {
    // Given
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    #[injectable]
    #[provider]
    #[provide(i32, 41)]
    struct Provider {
        #[lazy(|port: i32| {
            CALLS.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(10));
            Db(port + 1)
        })]
        db: LazyLock<Db>,
    }
    fn shared<T: Send + Sync>(value: T) -> T {
        value
    }
    let provider: Provider = shared(init!());
    assert!(!provider.db.is_initialized());
    let start = std::sync::Barrier::new(8);
    // When
    let addresses = std::thread::scope(|s| {
        let threads = (0..8)
            .map(|_| {
                s.spawn(|| {
                    start.wait();
                    provider.provide::<&Db>() as *const Db as usize
                })
            })
            .collect::<Vec<_>>();
        threads
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect::<Vec<_>>()
    });
    // Then
    assert!(addresses.iter().all(|&a| a == addresses[0]));
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(provider.db.get(), Some(&Db(42)));
}

#[test]
fn lazy_lock_fields_should_follow_the_ownership_of_lazy_fields() {
    // Given: a module export resolving its input with its owner, a root cache shared by its
    // scopes, and a scope cache fresh in each scope.
    #[injectable]
    #[module]
    struct Repos {
        #[lazy(|config: &Config| Repo(config.0 * 2))]
        repo: LazyLock<Repo>,
    }
    #[injectable]
    #[provider]
    #[scope(#[lazy(|db: &Db| Config(db.0 + 1))] LazyLock<Config>)]
    struct Provider {
        #[import]
        repos: Repos,
        #[provide]
        #[inject(Config(3))]
        config: Config,
        #[lazy(|| Db(10))]
        db: LazyLock<Db>,
    }
    let provider: Provider = init!();
    // When
    let (first, second) = (provider.scope(), provider.scope());
    // Then
    assert_eq!(provider.provide::<&Repo>(), &Repo(6));
    assert!(std::ptr::eq(
        first.provide::<&Db>(),
        second.provide::<&Db>()
    ));
    let (a, b): (&Config, &Config) = (first.provide(), second.provide());
    assert_eq!((a, b), (&Config(11), &Config(11)));
    assert!(!std::ptr::eq(a, b));
}

#[test]
fn lazy_lock_should_be_created_like_lazy() {
    let empty: LazyLock<i32> = LazyLock::default();
    assert_eq!(format!("{empty:?}"), "LazyLock(<uninit>)");
    assert_eq!(empty.get_or_init(|| 1), &1);
    assert_eq!(*empty.get_or_init(|| 2), 1);
    let set = LazyLock::from(3);
    assert_eq!(
        (set.get(), format!("{set:?}")),
        (Some(&3), "LazyLock(3)".to_owned())
    );
    assert!(LazyLock::initialized(4).is_initialized());
}

#[test]
fn lazy_lock_factories_requesting_their_own_value_should_panic_then_retry() {
    // Given: a factory reaching the concrete provider, which compile-time checks can't follow.
    static REENTER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
    #[provider]
    struct Provider {
        #[lazy(|| {
            let provider: &Provider = self;
            if REENTER.load(Ordering::SeqCst) {
                let _ = provider.provide::<&Db>();
            }
            Db(1)
        })]
        db: LazyLock<Db>,
    }
    let provider = Provider {
        db: LazyLock::uninit(),
    };
    // When: it panics, rather than waiting for itself.
    let reentered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        provider.provide::<&Db>();
    }));
    // Then
    let message = reentered.unwrap_err();
    let message = message.downcast_ref::<&str>().unwrap();
    assert!(message.starts_with("reentrant init"), "{message}");
    assert!(!provider.db.is_initialized());
    REENTER.store(false, Ordering::SeqCst);
    assert_eq!(provider.provide::<&Db>(), &Db(1));
}
