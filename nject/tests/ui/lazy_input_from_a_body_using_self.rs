use nject::{Lazy, provider};

struct Db(i32);
struct Config(i32);

// The body would run again to create the factory's input: a lazy factory's inputs never come
// from a `#[provide]` using `self`.
#[provider]
#[provide(Config, Config(self.provide::<&Db>().0 + 1))]
struct Provider {
    #[lazy(|config: Config| Db(config.0))]
    db: Lazy<Db>,
}

fn main() {
    let provider = Provider { db: Lazy::uninit() };
    let _ = provider.provide::<Config>();
}
