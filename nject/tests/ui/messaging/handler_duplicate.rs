use nject::handler;

struct Greet;

#[handler]
fn greet(_: Greet) {}

#[handler]
fn greet_again(_: Greet) {}

fn main() {}
