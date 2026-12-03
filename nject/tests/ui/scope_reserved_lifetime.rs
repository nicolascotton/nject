use nject::provider;

#[provider]
#[scope(#[arg] u8)]
struct ReservedLifetime<'scope>(&'scope str);

fn main() {}
