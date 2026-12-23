use nject::handler;

struct Message;
struct Dependency;

#[handler]
fn without_message() {}

#[handler]
fn generic<T>(_: Message, _: T) {}

#[handler]
fn generic_constant<const N: usize>(_: Message) -> [u8; N] {
    [0; N]
}

#[handler]
fn any_message<T>(_: T) {}

#[handler]
unsafe fn not_safe(_: Message) {}

struct Borrowing<'a>(&'a str);

#[handler]
fn shared_lifetime<'a>(message: Borrowing<'a>, _: &'a Dependency) -> &'a str {
    message.0
}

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
