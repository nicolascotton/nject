use nject::{module, provider, subscriber};

struct Signup;
struct MailError;
struct AuditError;

#[subscriber]
fn welcome(_: &Signup) -> Result<(), MailError> {
    Ok(())
}

#[subscriber]
fn audit(_: &Signup) -> Result<(), AuditError> {
    Ok(())
}

#[subscriber]
fn count(_: &Signup) -> u8 {
    1
}

#[module]
#[subscribe(welcome, audit)]
struct Accounts;

#[module]
#[subscribe(count)]
struct Stats;

#[provider]
struct App(#[import] Accounts);

#[provider]
struct Counter(#[import] Stats);

fn main() {
    let _ = App(Accounts).publish(&Signup).now();
    let _ = Counter(Stats).publish(&Signup).now();
}
