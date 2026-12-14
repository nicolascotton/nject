use nject::{Lazy, module, provider};

#[module]
#[provider]
struct Both(#[lazy] Lazy<u32>);

#[provider]
#[module]
struct Reversed(#[lazy] Lazy<u32>);

fn main() {}
