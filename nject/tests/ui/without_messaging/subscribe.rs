use nject::{module, provider};

#[module]
#[subscribe(welcome)]
struct Accounts;

#[provider]
#[subscribe(audit)]
struct App(#[import] Accounts);

fn main() {
    let _ = App(Accounts);
}
