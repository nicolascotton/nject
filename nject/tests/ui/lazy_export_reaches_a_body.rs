use nject::{Lazy, init, injectable, module, provider};

struct Db(i32);
struct Config(i32);

#[injectable]
#[module]
struct DbModule {
    #[lazy(|config: Config| Db(config.0))]
    db: Lazy<Db>,
}

// The module's lazy export would run the body again to create its input.
#[injectable]
#[provider]
#[provide(Config, Config(self.provide::<&Db>().0 + 1))]
struct Provider {
    #[import]
    module: DbModule,
}

fn main() {
    let provider: Provider = init!();
    let _ = provider.provide::<Config>();
}
