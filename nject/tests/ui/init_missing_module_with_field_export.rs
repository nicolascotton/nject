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
struct Provider(#[import] PoolModule, #[import] ConfigModule);

fn main() {
    // `PoolModule` is created from the export of `ConfigModule`, imported after it: `ConfigModule`
    // must be listed.
    let _provider: Provider = init!();
}
