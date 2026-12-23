#![cfg(feature = "messaging")]

use nject::{Handler, Message, Provider, handler, injectable, module, provider};
use std::cell::RefCell;
use std::fmt::Display;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

/// Runs a future to completion. The futures of these tests never wait, so polling them until
/// they are ready doesn't spin.
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
    }
}

fn assert_send<T: Send>(value: T) -> T {
    value
}

struct Config {
    greeting: &'static str,
}

#[injectable]
struct Greeter<'a> {
    config: &'a Config,
}

impl Greeter<'_> {
    fn greet(&self, name: &str) -> String {
        format!("{}, {name}!", self.config.greeting)
    }
}

#[provider]
struct App {
    #[provide]
    config: Config,
}

fn app() -> App {
    App {
        config: Config { greeting: "Hello" },
    }
}

struct Greet(&'static str);

#[handler]
fn greet(message: Greet, greeter: Greeter<'_>) -> String {
    greeter.greet(message.0)
}

#[test]
fn send_should_call_the_handler_with_the_message_and_its_dependencies() {
    assert_eq!(app().send(Greet("Ada")), "Hello, Ada!");
}

struct GreetLater(&'static str);

#[handler]
async fn greet_later(message: GreetLater, greeter: Greeter<'_>) -> String {
    greeter.greet(message.0)
}

#[test]
fn send_should_return_the_future_of_an_async_handler() {
    let app = app();
    let future = app.send(GreetLater("Ada"));
    assert_eq!(block_on(future), "Hello, Ada!");
}

#[test]
fn the_future_of_an_async_handler_should_be_send_when_its_dependencies_are() {
    let app = app();
    let future = assert_send(app.send(GreetLater("Ada")));
    assert_eq!(block_on(future), "Hello, Ada!");
}

#[test]
fn a_handler_should_borrow_dependencies_that_are_not_sync() {
    struct Count(RefCell<u8>);
    #[provider]
    struct Counter(#[provide] Count);
    struct Increment;
    #[handler]
    async fn increment(_: Increment, count: &Count) -> u8 {
        *count.0.borrow_mut() += 1;
        *count.0.borrow()
    }

    let counter = Counter(Count(RefCell::new(0)));
    assert_eq!(block_on(counter.send(Increment)), 1);
    assert_eq!(block_on(counter.send(Increment)), 2);
}

#[test]
fn a_handler_without_dependencies_should_be_called_with_its_message() {
    struct Double(u8);
    #[handler]
    fn double(message: Double) -> u8 {
        message.0 * 2
    }
    struct Halve(u8);
    #[handler]
    async fn halve(message: Halve) -> u8 {
        message.0 / 2
    }

    assert_eq!(app().send(Double(21)), 42);
    assert_eq!(block_on(app().send(Halve(84))), 42);
}

#[test]
fn a_handler_without_output_should_return_unit() {
    struct Record(u8);
    #[handler]
    fn record(message: Record, log: &RefCell<Vec<u8>>) {
        log.borrow_mut().push(message.0);
    }
    #[provider]
    struct Logger(#[provide] RefCell<Vec<u8>>);

    let logger = Logger(RefCell::new(Vec::new()));
    let () = logger.send(Record(1));
    let () = logger.send(Record(2));
    assert_eq!(*logger.0.borrow(), [1, 2]);
}

#[test]
fn a_handler_should_return_what_borrows_its_dependencies() {
    struct GetGreeting;
    #[handler]
    fn get_greeting(_: GetGreeting, config: &Config) -> &str {
        config.greeting
    }
    struct GetGreetingLater;
    #[handler]
    async fn get_greeting_later(_: GetGreetingLater, config: &Config) -> &str {
        config.greeting
    }

    let app = app();
    assert_eq!(app.send(GetGreeting), "Hello");
    assert_eq!(block_on(app.send(GetGreetingLater)), "Hello");
}

#[test]
fn a_handler_generic_over_lifetimes_should_get_its_dependencies_from_the_same_provider() {
    struct Introduce(&'static str);
    #[handler]
    fn introduce<'a, 'b>(message: Introduce, config: &'a Config, greeter: Greeter<'b>) -> &'a str
    where
        'b: 'a,
    {
        let _ = greeter.greet(message.0);
        config.greeting
    }

    assert_eq!(app().send(Introduce("Ada")), "Hello");
}

#[test]
fn a_handler_should_get_a_dependency_with_its_borrow_named_and_elided() {
    struct Same;
    #[handler]
    fn same<'a>(_: Same, named: &'a Config, elided: &Config, anonymous: &'_ Config) -> &'a str {
        assert!(std::ptr::eq(named, elided) && std::ptr::eq(named, anonymous));
        named.greeting
    }
    struct Greeters;
    #[handler]
    async fn greeters<'a>(_: Greeters, named: Greeter<'a>, elided: Greeter<'_>) -> bool {
        named.config.greeting == elided.config.greeting
    }

    let app = app();
    assert_eq!(app.send(Same), "Hello");
    assert!(block_on(app.send(Greeters)));
}

#[test]
#[allow(elided_lifetimes_in_paths)]
fn a_sync_handler_should_accept_lifetimes_hidden_in_paths() {
    struct Welcome(&'static str);
    #[handler]
    fn welcome(message: Welcome, greeter: Greeter) -> String {
        greeter.greet(message.0)
    }

    assert_eq!(app().send(Welcome("Ada")), "Hello, Ada!");
}

#[test]
fn a_handler_should_return_impl_trait() {
    struct Letters;
    #[handler]
    fn letters(_: Letters, config: &Config) -> impl Iterator<Item = char> + use<'_> {
        config.greeting.chars()
    }
    struct Display_;
    #[handler]
    async fn display(_: Display_, config: &Config) -> impl Display {
        config.greeting.len()
    }

    let app = app();
    assert_eq!(app.send(Letters).collect::<String>(), "Hello");
    assert_eq!(block_on(app.send(Display_)).to_string(), "5");
}

#[test]
fn a_handler_should_get_the_dependencies_that_its_inject_attributes_give() {
    struct Shout(&'static str);
    #[handler]
    fn shout(
        message: Shout,
        #[inject(3)] times: usize,
        #[inject(|config: &Config| config.greeting.to_uppercase())] greeting: String,
    ) -> String {
        format!("{greeting}, {}{}", message.0, "!".repeat(times))
    }
    struct ShoutLater(&'static str);
    #[handler]
    async fn shout_later(
        message: ShoutLater,
        #[inject(|greeter: Greeter<'_>| greeter.greet("you"))] greeting: String,
    ) -> String {
        format!("{greeting} {}", message.0)
    }

    let app = app();
    assert_eq!(app.send(Shout("Ada")), "HELLO, Ada!!!");
    assert_eq!(block_on(app.send(ShoutLater("Ada"))), "Hello, you! Ada");
}

#[test]
fn a_handler_should_get_the_dependencies_that_a_cfg_attr_injects() {
    struct Count;
    #[handler]
    fn count(
        _: Count,
        #[cfg_attr(test, inject(3))] injected: u8,
        #[cfg_attr(test, cfg_attr(test, inject(4)))] nested: u8,
        // Not injected: the provider gives it.
        #[cfg_attr(not(test), inject(unreachable!()))] config: &Config,
    ) -> usize {
        usize::from(injected + nested) + config.greeting.len()
    }

    assert_eq!(app().send(Count), 12);
}

#[test]
fn an_inject_attribute_should_name_the_lifetimes_of_the_handler() {
    struct Spell;
    // Clippy would find `'a` needless once the attribute is gone, which breaks without it.
    #[handler]
    fn spell<'a>(
        _: Spell,
        #[inject(|config: &'a Config| config.greeting.as_bytes())] letters: &'a [u8],
    ) -> &'a [u8] {
        letters
    }

    assert_eq!(app().send(Spell), b"Hello");
}

#[test]
fn a_handler_should_leave_out_the_arguments_that_cfg_removes() {
    struct Pick;
    #[handler]
    fn pick(
        _: Pick,
        #[cfg(not(test))] missing: &std::time::Duration,
        config: &Config,
        #[cfg_attr(test, cfg(not(test)))] removed: &std::time::Duration,
        #[cfg(test)] kept: Greeter<'_>,
    ) -> String {
        format!("{} {}", config.greeting, kept.greet("Ada"))
    }
    // Every dependency removed: the struct borrows the provider all the same.
    struct Nothing;
    #[handler]
    fn nothing(_: Nothing, #[cfg(not(test))] missing: &std::time::Duration) -> u8 {
        0
    }

    assert_eq!(app().send(Pick), "Hello Hello, Ada!");
    assert_eq!(app().send(Nothing), 0);
}

#[test]
fn a_handler_named_message_should_get_its_message() {
    struct Ping(u8);
    #[handler]
    fn message(message: Ping, config: &Config) -> usize {
        usize::from(message.0) + config.greeting.len()
    }

    assert_eq!(app().send(Ping(1)), 6);
}

#[test]
fn a_handler_should_bind_its_arguments_with_patterns() {
    struct Add(u8, u8);
    #[handler]
    fn add(Add(a, b): Add, _: &Config, mut offset: u8) -> u8 {
        offset += a;
        offset + b
    }
    #[provider]
    #[provide(u8, 10)]
    struct Offset(#[provide] Config);

    assert_eq!(Offset(Config { greeting: "" }).send(Add(1, 2)), 13);
}

#[test]
fn a_handler_should_get_static_dependencies_as_written() {
    struct Name;
    #[handler]
    fn name(_: Name, name: &'static str) -> &'static str {
        name
    }
    #[provider]
    #[provide(&'static str, "nject")]
    struct Named;

    assert_eq!(Named.send(Name), "nject");
}

#[test]
fn a_handler_should_get_the_dependencies_exported_by_modules() {
    trait Store {
        fn load(&self) -> u8;
    }
    struct Memory(u8);
    impl Store for Memory {
        fn load(&self) -> u8 {
            self.0
        }
    }
    #[module]
    struct StoreModule {
        #[export(dyn Store)]
        memory: Memory,
    }
    #[provider]
    struct Stored(#[import] StoreModule);
    struct Load;
    #[handler]
    fn load(_: Load, store: &dyn Store) -> u8 {
        store.load()
    }

    let stored = Stored(StoreModule { memory: Memory(42) });
    assert_eq!(stored.send(Load), 42);
}

/// The unit of work of a message entering the app, which every handler of a scope shares.
#[derive(Default)]
struct Work(RefCell<Vec<&'static str>>);

#[provider]
#[scope(#[arg] &'scope Work)]
struct Bus;

struct Outer;
struct Inner;

#[handler]
async fn outer(_: Outer, work: &Work, bus: &BusScope<'_>) -> usize {
    work.0.borrow_mut().push("outer");
    bus.send(Inner).await;
    work.0.borrow().len()
}

#[handler]
async fn inner(_: Inner, work: &Work) {
    work.0.borrow_mut().push("inner");
}

#[test]
fn a_handler_should_send_messages_on_its_scope_sharing_its_values() {
    let work = Work::default();
    assert_eq!(block_on(Bus.scope(&work).send(Outer)), 2);
    assert_eq!(*work.0.borrow(), ["outer", "inner"]);
}

impl Bus {
    /// Opens a scope for `message`, and sends it there: generic over the message, as an app's
    /// entry point committing what the handlers record would be.
    async fn run<M, R>(&self, message: M) -> (R, Vec<&'static str>)
    where
        M: Message,
        for<'s> BusScope<'s>: Provider<'s, M::Handler<'s>>,
        for<'s> <M::Handler<'s> as Handler<M>>::Output: Future<Output = R>,
    {
        let work = Work::default();
        let output = self.scope(&work).send(message).await;
        (output, work.0.into_inner())
    }
}

#[test]
fn generic_code_should_send_a_message_on_a_scope_it_opens() {
    assert_eq!(block_on(Bus.run(Outer)), (2, vec!["outer", "inner"]));
}

#[test]
fn generic_code_should_send_a_message_to_any_provider_creating_its_handler() {
    fn send<'p, P>(provider: &'p P) -> String
    where
        P: Provider<'p, <Greet as Message>::Handler<'p>>,
    {
        let handler: <Greet as Message>::Handler<'p> = provider.provide();
        handler.handle(Greet("Ada"))
    }

    assert_eq!(send(&app()), "Hello, Ada!");
}

mod visibility {
    use nject::handler;

    /// A public message, handled by a private function of a private module.
    pub struct Ping;

    #[handler]
    fn ping(_: Ping, count: &u8) -> u8 {
        *count
    }
}

#[test]
fn a_private_handler_should_handle_a_public_message() {
    #[provider]
    struct Counted(#[provide] u8);
    assert_eq!(Counted(7).send(visibility::Ping), 7);
}

#[test]
fn a_disabled_handler_should_not_handle_its_message() {
    struct Pick;
    #[handler]
    #[cfg(not(test))]
    fn disabled(_: Pick) -> u8 {
        1
    }
    #[handler]
    #[cfg(test)]
    fn enabled(_: Pick) -> u8 {
        2
    }

    assert_eq!(app().send(Pick), 2);
}

#[test]
fn a_handler_disabled_by_cfg_attr_should_not_handle_its_message() {
    struct Pick;
    #[handler]
    #[cfg_attr(test, cfg(any()))]
    fn disabled(_: Pick) -> u8 {
        1
    }
    #[handler]
    #[cfg_attr(not(test), cfg(any()))]
    fn enabled(_: Pick) -> u8 {
        2
    }

    assert_eq!(app().send(Pick), 2);
}

mod private_output {
    use nject::handler;

    pub struct Sync;
    pub struct Async;

    /// Private to the crate, returned for public messages.
    pub(crate) struct View(pub u8);

    #[handler]
    fn sync(_: Sync, value: &u8) -> View {
        View(*value)
    }

    #[handler]
    async fn r#async(_: Async, value: &u8) -> View {
        View(*value)
    }
}

#[test]
fn a_handler_of_a_public_message_should_return_a_private_type() {
    #[provider]
    struct Values(#[provide] u8);

    let values = Values(5);
    assert_eq!(values.send(private_output::Sync).0, 5);
    assert_eq!(block_on(values.send(private_output::Async)).0, 5);
}

mod generic_messages {
    use super::*;
    use std::collections::HashMap;
    use std::hash::Hash;
    use std::marker::PhantomData;

    struct Repository<T>(RefCell<Vec<T>>);

    trait Entity: Clone {
        const TABLE: &'static str;
        type Id: PartialEq;
        fn id(&self) -> Self::Id;
    }

    #[derive(Clone, Debug, PartialEq)]
    struct User(u8, &'static str);

    impl Entity for User {
        const TABLE: &'static str = "users";
        type Id = u8;
        fn id(&self) -> u8 {
            self.0
        }
    }

    #[derive(Clone, Debug, PartialEq)]
    struct Order(&'static str);

    impl Entity for Order {
        const TABLE: &'static str = "orders";
        type Id = &'static str;
        fn id(&self) -> &'static str {
            self.0
        }
    }

    #[provider]
    struct Store(
        #[provide] Config,
        #[provide] Repository<User>,
        #[provide] Repository<Order>,
    );

    fn store() -> Store {
        Store(
            Config { greeting: "Hello" },
            Repository(RefCell::new(vec![User(1, "Ada")])),
            Repository(RefCell::new(vec![])),
        )
    }

    #[test]
    fn a_handler_should_be_generic_over_the_types_of_its_message() {
        struct Show<T>(T);
        #[handler]
        fn show<T: Display>(message: Show<T>, config: &Config) -> String {
            format!("{} {}", config.greeting, message.0)
        }

        assert_eq!(store().send(Show(42)), "Hello 42");
        assert_eq!(store().send(Show("Ada")), "Hello Ada");
        // What only the message holds can borrow.
        let name = String::from("Bob");
        assert_eq!(store().send(Show(name.as_str())), "Hello Bob");
    }

    #[test]
    fn a_generic_handler_should_get_the_dependencies_of_its_types() {
        struct Save<T>(T);
        #[handler]
        fn save<T: Entity>(message: Save<T>, repository: &Repository<T>) -> usize {
            repository.0.borrow_mut().push(message.0);
            repository.0.borrow().len()
        }
        struct Find<T: Entity>(T::Id);
        #[handler]
        async fn find<T>(message: Find<T>, repository: &Repository<T>) -> Option<T>
        where
            T: Entity,
        {
            let entities = repository.0.borrow();
            entities.iter().find(|e| e.id() == message.0).cloned()
        }

        let store = store();
        assert_eq!(store.send(Save(User(2, "Bob"))), 2);
        assert_eq!(store.send(Save(Order("tea"))), 1);
        assert_eq!(block_on(store.send(Find::<User>(2))), Some(User(2, "Bob")));
        assert_eq!(block_on(store.send(Find::<Order>("coffee"))), None);
    }

    #[test]
    fn a_generic_handler_should_return_its_types_and_what_borrows_its_dependencies() {
        struct Echo<T>(T);
        #[handler]
        fn echo<T>(message: Echo<T>) -> T {
            message.0
        }
        struct EchoLater<T>(T);
        #[handler]
        async fn echo_later<T>(message: EchoLater<T>, _: &Config) -> Option<T> {
            Some(message.0)
        }
        struct Id<T>(T);
        #[handler]
        fn id<T: Entity>(message: Id<T>) -> T::Id {
            message.0.id()
        }
        struct All<T>(PhantomData<T>);
        #[handler]
        fn all<T>(_: All<T>, repository: &Repository<T>) -> &RefCell<Vec<T>> {
            &repository.0
        }

        let store = store();
        assert_eq!(store.send(Echo("a")), "a");
        assert_eq!(block_on(store.send(EchoLater(3))), Some(3));
        assert_eq!(store.send(Id(User(7, "Eve"))), 7);
        let users: &RefCell<Vec<User>> = store.send(All(PhantomData));
        assert_eq!(users.borrow().len(), 1);
    }

    #[test]
    fn a_generic_handler_should_keep_its_bounds() {
        trait Load<'a> {
            fn load(source: &'a str) -> Self;
        }
        impl<'a> Load<'a> for &'a str {
            fn load(source: &'a str) -> Self {
                source
            }
        }
        impl Load<'_> for usize {
            fn load(source: &str) -> Self {
                source.len()
            }
        }
        struct Fetch<T>(PhantomData<T>);
        // `'a` is the provider borrow: required for any.
        #[handler]
        fn fetch<'a, T: Load<'a>>(_: Fetch<T>, config: &'a Config) -> T {
            T::load(config.greeting)
        }
        /// Needs its bounds to be well formed.
        #[injectable]
        struct Index<K: Hash + Eq, V: Default>(#[inject(HashMap::new())] HashMap<K, V>);
        struct Get<K, V>(K, PhantomData<V>);
        #[handler]
        fn get<K, V>(message: Get<K, V>, mut index: Index<K, V>) -> V
        where
            K: Hash + Eq,
            V: Default,
            Vec<V>: Default,
        {
            index.0.remove(&message.0).unwrap_or_default()
        }
        struct Measure<'a, T: ?Sized>(&'a T);
        #[handler]
        fn measure<T: ?Sized + AsRef<[u8]>>(message: Measure<'_, T>, _: &Config) -> usize {
            message.0.as_ref().len()
        }

        assert_eq!(store().send(Fetch::<usize>(PhantomData)), 5);
        assert_eq!(store().send(Get("a", PhantomData::<u8>)), 0);
        assert_eq!(store().send(Measure("abc")), 3);
        assert_eq!(store().send(Measure(&[1_u8, 2][..])), 2);
    }

    #[test]
    fn a_generic_handler_should_keep_a_bound_for_any_lifetime_that_names_the_provider() {
        trait Join<'a, 'b> {
            fn join(&self, left: &'a str, right: &'b str) -> String;
        }
        impl<'a, 'b> Join<'a, 'b> for char {
            fn join(&self, left: &'a str, right: &'b str) -> String {
                format!("{left}{self}{right}")
            }
        }
        trait Longest<'a, 'b> {
            fn longest(&self, left: &'a str, right: &'b str) -> usize;
        }
        impl<'a, 'b> Longest<'a, 'b> for char {
            fn longest(&self, left: &'a str, right: &'b str) -> usize {
                left.len().max(right.len())
            }
        }
        struct Pair<T>(T);
        #[handler]
        fn pair<'a, T: for<'b> Join<'a, 'b>>(message: Pair<T>, config: &'a Config) -> String {
            message.0.join(config.greeting, &String::from("Ada"))
        }
        struct Pairs<T>(T);
        // Each bound of a predicate is for its own lifetimes.
        #[handler]
        fn pairs<'a, T>(message: Pairs<T>, config: &'a Config) -> String
        where
            T: for<'b> Join<'a, 'b> + for<'b> Longest<'a, 'b> + Copy,
        {
            let name = String::from("Ada");
            let joined = message.0.join(config.greeting, &name);
            format!("{joined} {}", message.0.longest(config.greeting, &name))
        }

        assert_eq!(store().send(Pair('-')), "Hello-Ada");
        assert_eq!(store().send(Pairs('+')), "Hello+Ada 5");
    }

    #[test]
    fn a_generic_handler_should_keep_the_bounds_of_associated_types_that_name_the_provider() {
        trait Load<'a> {
            type Output;
            fn load(source: &'a str) -> Self::Output;
        }
        impl<'a> Load<'a> for User {
            type Output = &'a str;
            fn load(source: &'a str) -> &'a str {
                source
            }
        }
        struct Show<T>(PhantomData<T>);
        #[handler]
        fn show<'a, T: Load<'a> + Clone>(_: Show<T>, config: &'a Config) -> String
        where
            T::Output: Display,
        {
            T::load(config.greeting).to_string()
        }
        struct Read<T, U>(PhantomData<(T, U)>);
        // A dependency can use the type, and other bounds its associated type.
        #[handler]
        async fn read<'a, T, U>(
            _: Read<T, U>,
            config: &'a Config,
            repository: &Repository<T>,
        ) -> (usize, U)
        where
            T: Load<'a>,
            U: From<T::Output>,
        {
            let count = repository.0.borrow().len();
            (count, T::load(config.greeting).into())
        }
        /// Needs a bound on an associated type to be well formed.
        #[injectable]
        struct Ids<T: Entity>(#[inject(vec![])] Vec<T::Id>)
        where
            T::Id: Display;
        struct Count<T>(PhantomData<T>);
        // The trait of `T::Id` doesn't name the provider.
        #[handler]
        fn count<'a, T: Load<'a> + Entity>(_: Count<T>, _: &'a Config, ids: Ids<T>) -> usize
        where
            T::Id: Display,
        {
            ids.0.len()
        }

        assert_eq!(store().send(Show::<User>(PhantomData)), "Hello");
        let read = block_on(store().send(Read::<User, String>(PhantomData)));
        assert_eq!(read, (1, "Hello".to_owned()));
        assert_eq!(store().send(Count::<User>(PhantomData)), 0);
    }

    #[test]
    fn a_handler_should_be_generic_over_constants() {
        struct Page<const SIZE: usize, T>(PhantomData<T>);
        #[handler]
        fn page<const SIZE: usize, T: Entity>(
            _: Page<SIZE, T>,
            repository: &Repository<T>,
        ) -> [Option<T>; SIZE] {
            let entities = repository.0.borrow();
            std::array::from_fn(|i| entities.get(i).cloned())
        }

        assert_eq!(
            store().send(Page::<2, User>(PhantomData)),
            [Some(User(1, "Ada")), None]
        );
    }

    #[test]
    fn a_handler_should_be_generic_over_the_types_that_its_bounds_give() {
        struct With<F>(F);
        #[handler]
        fn with<F: FnOnce(&Config) -> R, R>(message: With<F>, config: &Config) -> R {
            (message.0)(config)
        }
        struct Join<I>(I);
        #[handler]
        async fn join<I, T>(message: Join<I>, config: &Config) -> String
        where
            I: IntoIterator<Item = T>,
            T: Display,
        {
            let items = message.0.into_iter().map(|item| item.to_string());
            items.collect::<Vec<_>>().join(config.greeting)
        }

        let length = store().send(With(|config: &Config| config.greeting.len()));
        assert_eq!(length, 5);
        assert_eq!(block_on(store().send(Join([1, 2]))), "1Hello2");
    }

    #[test]
    fn an_inject_attribute_should_name_the_types_of_a_generic_handler() {
        struct Describe<T>(PhantomData<T>);
        #[handler]
        fn describe<T: Entity>(
            _: Describe<T>,
            #[inject(|r: &Repository<T>| r.0.borrow().len())] count: usize,
            #[inject(T::TABLE)] table: &str,
        ) -> String {
            format!("{count} {table}")
        }

        assert_eq!(store().send(Describe::<User>(PhantomData)), "1 users");
        assert_eq!(store().send(Describe::<Order>(PhantomData)), "0 orders");
    }

    #[test]
    fn a_generic_handler_should_leave_out_the_arguments_that_cfg_removes() {
        struct Keep<T>(T);
        #[handler]
        fn keep<T: Entity>(
            message: Keep<T>,
            #[cfg(not(test))] _missing: &std::time::Duration,
            #[cfg(test)] repository: &Repository<T>,
        ) -> usize {
            let _ = message.0;
            repository.0.borrow().len()
        }

        assert_eq!(store().send(Keep(User(1, ""))), 1);
    }

    #[test]
    fn the_future_of_a_generic_handler_should_be_send_when_its_dependencies_are() {
        struct Later<T>(T);
        #[handler]
        async fn later<T: Display>(message: Later<T>, config: &Config) -> String {
            format!("{} {}", config.greeting, message.0)
        }

        let app = app();
        let future = assert_send(app.send(Later(1)));
        assert_eq!(block_on(future), "Hello 1");
    }

    #[test]
    fn a_generic_handler_should_return_impl_trait() {
        struct Repeat<T>(T);
        #[handler]
        fn repeat<T: Clone>(message: Repeat<T>, config: &Config) -> impl Iterator<Item = T> {
            std::iter::repeat_n(message.0, config.greeting.len())
        }

        assert_eq!(app().send(Repeat(1_u8)).collect::<Vec<_>>(), [1; 5]);
    }

    #[test]
    fn generic_code_should_send_a_generic_message() {
        struct Log<T>(T);
        #[handler]
        async fn log<T: Into<&'static str>>(message: Log<T>, work: &Work) -> usize {
            work.0.borrow_mut().push(message.0.into());
            work.0.borrow().len()
        }

        assert_eq!(block_on(Bus.run(Log("entry"))), (1, vec!["entry"]));
    }
}

mod borrowing_messages {
    use super::*;

    struct Rename<'a> {
        old: &'a str,
        new: &'a str,
    }

    #[handler]
    fn rename(message: Rename<'_>, config: &Config) -> String {
        format!("{} {} -> {}", config.greeting, message.old, message.new)
    }

    struct Find<'a>(&'a str);

    #[handler]
    async fn find(message: Find<'_>, config: &Config) -> bool {
        config.greeting.contains(message.0)
    }

    #[test]
    fn a_handler_should_get_a_message_that_borrows() {
        let app = app();
        let (old, new) = (String::from("milk"), String::from("oat milk"));
        let renamed = app.send(Rename {
            old: &old,
            new: &new,
        });
        drop((old, new));
        assert_eq!(renamed, "Hello milk -> oat milk");
    }

    #[test]
    fn an_async_handler_should_get_a_message_that_borrows() {
        let app = app();
        let text = String::from("ell");
        let future = assert_send(app.send(Find(&text)));
        assert!(block_on(future));
    }

    #[test]
    fn a_handler_should_get_its_message_by_reference() {
        struct Draft(Vec<u8>);
        #[handler]
        fn read(message: &Draft) -> usize {
            message.0.len()
        }
        #[handler]
        fn write(message: &mut Draft, config: &Config) {
            message.0.extend(config.greeting.bytes());
        }

        let mut draft = Draft(vec![]);
        app().send(&mut draft);
        assert_eq!(app().send(&draft), 5);
    }

    #[test]
    fn a_handler_should_return_what_borrows_its_message() {
        struct First<'a>(&'a str);
        // Without another borrow, the elided lifetime of the output is that of the message.
        #[handler]
        fn first(message: First<'_>) -> Option<&str> {
            message.0.split(' ').next()
        }
        struct Last<'a>(&'a str);
        #[handler]
        fn last<'m>(message: Last<'m>, _: &Config) -> &'m str {
            message.0.split(' ').next_back().unwrap()
        }
        struct Later<'a>(&'a str);
        #[handler]
        async fn later<'m>(message: Later<'m>, _: &Config) -> &'m str {
            message.0
        }
        struct Words<'a>(&'a str);
        #[handler]
        fn words(message: Words<'_>) -> impl Iterator<Item = &str> {
            message.0.split(' ')
        }

        // They outlive the provider.
        let text = String::from("oat milk");
        let (first, last, later) = {
            let app = app();
            let later = block_on(app.send(Later(&text)));
            (app.send(First(&text)), app.send(Last(&text)), later)
        };
        assert_eq!((first, last, later), (Some("oat"), "milk", "oat milk"));
        assert_eq!(app().send(Words(&text)).count(), 2);
    }

    #[test]
    fn a_handler_should_return_what_borrows_its_dependencies_rather_than_its_message() {
        struct Get<'a>(&'a str);
        #[handler]
        fn get<'c>(message: Get<'_>, config: &'c Config) -> &'c str {
            &config.greeting[message.0.len()..]
        }
        struct Both<'a>(&'a str);
        #[handler]
        fn both<'m, 'c>(message: Both<'m>, config: &'c Config) -> (&'m str, &'c str) {
            (message.0, config.greeting)
        }

        let app = app();
        let rest = app.send(Get(&String::from("Hel")));
        assert_eq!(rest, "lo");
        assert_eq!(app.send(Both("Ada")), ("Ada", "Hello"));
    }

    #[test]
    fn a_handler_should_keep_the_bounds_between_the_lifetimes_of_its_message() {
        struct Pick<'a, 'b>(&'a str, &'b str);
        #[handler]
        fn pick<'a, 'b: 'a>(message: Pick<'a, 'b>, config: &Config) -> &'a str {
            match message.0.starts_with(config.greeting) {
                true => message.0,
                false => message.1,
            }
        }
        struct Longest<'a, 'b>(&'a str, &'b str);
        #[handler]
        fn longest<'a, 'b>(message: Longest<'a, 'b>) -> &'a str
        where
            'b: 'a,
        {
            std::cmp::max_by_key(message.0, message.1, |s| s.len())
        }

        assert_eq!(app().send(Pick("Bye", "Ada")), "Ada");
        assert_eq!(app().send(Longest("Hello", "Ada")), "Hello");
    }

    #[test]
    fn a_message_and_a_dependency_should_share_a_lifetime_that_the_output_does_not_name() {
        struct Compare<'a>(&'a str);
        #[handler]
        fn compare<'a>(message: Compare<'a>, config: &'a Config) -> bool {
            message.0 == config.greeting
        }

        assert!(app().send(Compare(&String::from("Hello"))));
    }

    #[test]
    fn an_async_handler_should_take_a_message_and_a_dependency_sharing_a_lifetime() {
        struct Compare<'a>(&'a str);
        #[handler]
        async fn compare<'a>(message: Compare<'a>, config: &'a Config) -> bool {
            std::future::ready(()).await;
            message.0 == config.greeting
        }
        struct Outlived<'a>(&'a str);
        // As with the same lifetime: `'x` ties them, through `'y`.
        #[handler]
        async fn outlived<'m, 'y: 'm, 'x: 'y>(message: Outlived<'m>, config: &'x Config) -> usize {
            message.0.len() + config.greeting.len()
        }

        let (app, text) = (app(), String::from("Hello"));
        assert!(block_on(assert_send(app.send(Compare(&text)))));
        assert_eq!(block_on(assert_send(app.send(Outlived(&text)))), 10);
    }

    #[test]
    fn a_handler_should_return_impl_trait_borrowing_only_what_it_names() {
        struct Words<'a>(&'a str);
        #[handler]
        fn words<'m>(message: Words<'m>, _: &Config) -> impl Iterator<Item = &'m str> + use<'m> {
            message.0.split(' ')
        }
        struct Items<'a, T>(&'a [T]);
        #[handler]
        fn items<'m, T: Ord>(
            message: Items<'m, T>,
            _: &Config,
        ) -> impl Iterator<Item = &'m T> + use<'m, T> {
            message.0.iter()
        }
        struct Letters<'a>(&'a str);
        // Both are the provider borrow.
        #[handler]
        fn letters<'a, 'b>(
            message: Letters<'_>,
            config: &'a Config,
            other: &'b Config,
        ) -> impl Iterator<Item = char> + use<'a, 'b> {
            let _ = message.0;
            config.greeting.chars().chain(other.greeting.chars())
        }
        struct Lengths<'a>(&'a str);
        #[handler]
        fn lengths<'a>(
            message: Lengths<'a>,
            config: &'a Config,
        ) -> impl Iterator<Item = usize> + use<> {
            [message.0.len(), config.greeting.len()].into_iter()
        }
        struct Fixed;
        // Without dependencies, the handler borrows nothing.
        #[handler]
        fn fixed<'a>(_: Fixed) -> impl Iterator<Item = &'a str> + use<'a> {
            ["fixed"].into_iter()
        }

        let text = String::from("oat milk");
        // They outlive the provider.
        let (words, items) = {
            let app = app();
            (app.send(Words(&text)), app.send(Items(&[1, 2, 3])))
        };
        assert_eq!((words.count(), items.count()), (2, 3));
        // They outlive the message.
        let app = app();
        let letters = app.send(Letters(&String::from("tea")));
        let lengths = app.send(Lengths(&String::from("tea")));
        assert_eq!((letters.count(), lengths.sum()), (10, 8));
        assert_eq!(app.send(Fixed).count(), 1);
    }

    #[test]
    fn a_message_should_hold_a_function_naming_a_lifetime_of_its_handler() {
        struct Apply<F>(F);
        #[handler]
        fn apply<'a>(message: Apply<fn(&'a str) -> &'a str>) -> &'a str {
            (message.0)("oat ")
        }
        struct Measure<'a, T: ?Sized>(&'a T);
        #[handler]
        fn measure<'m, 'a>(
            message: Measure<'m, dyn Fn(&'a str) -> usize + 'm>,
            _: &Config,
        ) -> usize {
            (message.0)("milk")
        }
        struct Any<F>(F);
        // Its elided lifetimes are its own.
        #[handler]
        fn any(message: Any<fn(&str) -> &str>, config: &Config) -> usize {
            (message.0)(config.greeting).len()
        }

        let measure: &dyn Fn(&'static str) -> usize = &|text| text.len();
        let trim: fn(&'static str) -> &'static str = str::trim;
        assert_eq!(app().send(Apply(trim)), "oat");
        assert_eq!(app().send(Measure(measure)), 4);
        assert_eq!(app().send(Any::<fn(&str) -> &str>(str::trim)), 5);
    }

    #[test]
    fn a_generic_handler_should_get_a_message_that_borrows() {
        struct Largest<'a, T>(&'a [T]);
        #[handler]
        fn largest<'m, T: Ord>(message: Largest<'m, T>, _: &Config) -> Option<&'m T> {
            message.0.iter().max()
        }
        trait Parse<'a>: Sized {
            fn parse(text: &'a str) -> Option<Self>;
        }
        impl<'a> Parse<'a> for &'a str {
            fn parse(text: &'a str) -> Option<Self> {
                text.split(' ').next()
            }
        }
        struct Read<'a, T>(&'a str, std::marker::PhantomData<T>);
        // A bound naming the lifetime of the message.
        #[handler]
        async fn read<'m, T: Parse<'m>>(message: Read<'m, T>, _: &Config) -> Option<T> {
            T::parse(message.0)
        }

        assert_eq!(app().send(Largest(&[1, 3, 2])), Some(&3));
        let text = String::from("oat milk");
        let read: Option<&str> = block_on(app().send(Read(&text, std::marker::PhantomData)));
        assert_eq!(read, Some("oat"));
    }

    #[test]
    fn generic_code_should_send_a_message_that_borrows() {
        struct Record<'a>(&'a RefCell<u8>);
        #[handler]
        async fn record(message: Record<'_>, work: &Work) {
            work.0.borrow_mut().push("record");
            *message.0.borrow_mut() += 1;
        }

        let count = RefCell::new(0);
        assert_eq!(block_on(Bus.run(Record(&count))), ((), vec!["record"]));
        assert_eq!(*count.borrow(), 1);
    }
}
