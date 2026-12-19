use nject::handler;

struct Message;
struct Dependency;

#[handler]
fn without_message() {}

#[handler]
fn generic<T>(_: Message, _: T) {}

#[handler]
unsafe fn not_safe(_: Message) {}

#[handler]
fn borrowed(_: &Message) {}

#[handler]
fn borrowed_for<'a>(_: Option<&'a Message>) {}

#[handler]
fn opaque_message(_: impl Sized) {}

#[handler]
fn opaque_dependency(_: Message, _: impl Sized) {}

#[handler(Message)]
fn with_args(_: Dependency) {}

struct Service;

impl Service {
    #[handler]
    fn method(&self, _: Message) {}
}

#[handler]
struct NotAFunction;

fn main() {}
