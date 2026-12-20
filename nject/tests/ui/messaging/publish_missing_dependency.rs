use nject::{module, provider, subscriber};

struct Mailer;
struct Signup;

#[subscriber]
async fn welcome(_: &Signup, _mailer: &Mailer) {}

#[module]
#[subscribe(welcome)]
struct Accounts;

#[provider]
struct App(#[import] Accounts);

fn main() {
    let _ = App(Accounts).publish(&Signup);
}
