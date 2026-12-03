use nject::{init, injectable, module, provider};

#[injectable]
struct Config(#[inject(5432)] u16);

#[injectable]
#[module]
struct ConfigModule(#[export] Config);

#[injectable]
#[module]
#[export(u16, self.0.0)]
struct PortModule<'a>(&'a Config);

#[injectable]
#[provider]
struct Provider<'a>(#[import] PortModule<'a>);

// The elided lifetime borrows a module that `init!` keeps in a local variable.
fn escape() -> Provider<'static> {
    init! { let provider: Provider = ConfigModule, PortModule<'_>; }
    provider
}

fn main() {}
