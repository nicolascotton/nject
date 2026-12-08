use nject::provider;

struct Config(u16);

// Given with a lifetime of the provider, the reference can be requested for that lifetime.
#[provider]
#[provide(&'a Config, self.config)]
struct Provider<'a> {
    config: &'a Config,
}

// A bound for every provider borrow can't get it: the provider would have to be `'static`.
fn port<P>(provider: &P) -> u16
where
    for<'p> P: nject::Provider<'p, &'p Config>,
{
    let config: &Config = provider.provide();
    config.0
}

fn main() {
    let config = Config(5432);
    let _ = port(&Provider { config: &config });
}
