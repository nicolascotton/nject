use nject::{All, provider};

// Iterating over a type requires a source of it.
#[provider]
#[provide(u16, |values: All<u8>| values.count() as u16)]
struct Provider;

fn main() {}
