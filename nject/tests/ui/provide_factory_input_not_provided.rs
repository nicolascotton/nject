use nject::provider;

struct Config;

// The provider can't give the factory input: reported at the `#[provide]`.
#[provider]
#[provide(String, |_config: &Config| String::new())]
struct P;

fn main() {}
