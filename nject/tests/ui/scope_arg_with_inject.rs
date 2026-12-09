use nject::provider;

// The caller gives an arg to the scope method: it can't have a factory.
#[provider]
#[scope(#[arg] #[inject(5)] u8)]
struct Provider;

fn main() {}
