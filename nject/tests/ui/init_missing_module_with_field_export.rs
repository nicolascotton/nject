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

struct Pool {
    port: u16,
}

#[injectable]
#[module]
struct PoolModule {
    #[inject(|config: &'prov Config| Pool { port: config.0 })]
    #[export]
    pool: Pool,
}

#[injectable]
#[provider]
struct Provider(#[import] ConfigModule, #[import] PoolModule);

fn main() {
    // `PoolModule` is created from the export of `ConfigModule`, which must be listed.
    let _provider: Provider = init!();
}
