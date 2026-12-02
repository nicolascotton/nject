#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::{init, injectable, module, provider};

#[injectable]
#[module]
#[export(u16, 5432)]
struct ConfigModule;

struct Pool {
    port: u16,
}

#[injectable]
#[module]
struct PoolModule {
    #[inject(|port: u16| Pool { port })]
    #[export]
    pool: Pool,
}

#[injectable]
#[provider]
struct Provider(#[import] PoolModule);

fn main() {
    // `PoolModule` is created from the export of `ConfigModule`, which must be listed first.
    let _provider: Provider = init!(PoolModule, ConfigModule);
}
