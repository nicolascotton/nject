use nject::subscriber;

struct Event;

#[subscriber]
fn by_value(_: Event) {}

#[subscriber]
fn by_mutable_reference(_: &mut Event) {}

#[subscriber]
fn text(_: &str) {}

#[subscriber]
fn bytes(_: &[u8]) {}

#[subscriber]
fn object(_: &dyn std::fmt::Debug) {}

#[subscriber]
fn without_event() {}

#[subscriber]
fn generic<T>(_: &Event, _: T) {}

#[subscriber]
unsafe fn not_safe(_: &Event) {}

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
