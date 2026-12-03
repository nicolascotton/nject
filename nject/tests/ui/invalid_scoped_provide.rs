use nject::provider;

#[provider]
#[scope(#[arg] #[provide(u8, |a, b| a + b)] u8)]
struct Root;

fn main() {}
