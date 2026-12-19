use nject::{handler, subscriber};

struct Greet;

#[handler]
fn greet(#[inject(Greet)] _: Greet) {}

struct Signup;

#[subscriber]
fn welcome(#[inject(&Signup)] _: &Signup) {}

fn main() {}
