use nject::{module, provider, subscriber};

struct Signup;

#[subscriber]
fn welcome(_: &Signup) {}

#[subscriber]
async fn notify(_: &Signup) {}

#[module]
#[subscribe(welcome, notify)]
struct Accounts;

#[provider]
struct App(#[import] Accounts);

fn main() {
    App(Accounts).publish(&Signup).now();
}
