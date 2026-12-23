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
fn any_reference<T>(_: &T) {}

struct Holding<T>(T);

#[handler]
fn associated_type<T: Iterator>(_: Holding<T::Item>) {}

#[handler]
unsafe fn not_safe(_: Message) {}

struct Borrowing<'a>(&'a str);

#[handler]
fn shared_lifetime<'a>(message: Borrowing<'a>, _: &'a Dependency) -> &'a str {
    message.0
}

struct Parsing<'a, T>(&'a str, T);

trait Parse<'a> {}

#[handler]
fn shared_lifetime_of_a_bound<'a, T: Parse<'a>>(_: Parsing<'a, T>, _: &'a Dependency) {}

struct Outlived<'a>(&'a str);

#[handler]
fn outlived_lifetime<'m, 'd: 'm>(message: Outlived<'m>, _: &'d Dependency) -> &'m str {
    message.0
}

struct Outliving<'a, T>(&'a str, T);

#[handler]
fn outliving_lifetime<'m, 'd, T>(_: Outliving<'m, T>, _: &'d Dependency)
where
    'm: 'd,
    T: Parse<'d>,
{
}

#[handler]
fn opaque_output(_: Message, dependency: &Dependency) -> Option<impl Sized> {
    Some(dependency)
}

#[handler]
async fn opaque_async_output(_: Message, dependency: &Dependency) -> impl Sized {
    dependency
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
