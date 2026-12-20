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
