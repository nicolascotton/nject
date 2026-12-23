use nject::handler;

struct Greet;

// `inject` goes to the field of the dependency, and the argument keeps the other attributes.
#[handler]
fn greet(_: Greet, #[cfg_attr(test, inject(1), allow(unused))] _count: u8) {}

struct Count;

#[handler]
fn count(_: Count, #[cfg_attr(all(), cfg_attr(all(), allow(unused), inject(2)))] _count: u8) {}

fn main() {}
