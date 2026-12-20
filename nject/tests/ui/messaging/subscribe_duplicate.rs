use nject::{module, provider, subscriber};

struct Signup;

#[subscriber]
fn welcome(_: &Signup) {}

#[subscriber]
fn audit(_: &Signup) {}

#[module]
#[subscribe(welcome, audit, welcome)]
struct Accounts;

#[provider]
#[subscribe(audit)]
#[subscribe(welcome, audit)]
struct App(#[import] Accounts);

// The same subscriber, by two different paths.
#[module]
#[subscribe(welcome, self::welcome)]
struct Aliased;

fn main() {}
