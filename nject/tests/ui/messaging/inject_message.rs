use nject::handler;

struct Greet;

#[handler]
fn greet(#[inject(Greet)] _: Greet) {}

fn main() {}
