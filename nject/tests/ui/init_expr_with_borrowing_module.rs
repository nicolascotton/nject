#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::{init, injectable, module, provider};

#[injectable]
struct Config(#[inject(5432)] u16);

#[injectable]
#[module]
struct ConfigModule {
    #[export]
    config: Config,
}

#[injectable]
#[module]
#[export(u16, self.0.0)]
struct PortModule<'a>(&'a Config);

#[injectable]
#[provider]
struct Provider<'a>(#[import] PortModule<'a>);

fn main() {
    let _provider: Provider = init!(ConfigModule, PortModule<'a>);
}
