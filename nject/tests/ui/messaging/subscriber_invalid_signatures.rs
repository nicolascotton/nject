use nject::subscriber;

struct Event;
struct Borrowing<'a>(&'a str);

#[subscriber]
fn by_value(_: Event) {}

#[subscriber]
fn by_mutable_reference(_: &mut Event) {}

#[subscriber]
fn without_event() {}

#[subscriber]
fn generic<T>(_: &Event, _: T) {}

#[subscriber]
unsafe fn not_safe(_: &Event) {}

#[subscriber]
fn borrowing_event<'a>(_: &Borrowing<'a>) {}

#[subscriber]
fn opaque_dependency(_: &Event, _: impl Sized) {}

#[subscriber(Event)]
fn with_args(_: &Event) {}

struct Service;

impl Service {
    #[subscriber]
    fn method(&self, _: &Event) {}
}

#[subscriber]
struct NotAFunction;

fn main() {}
