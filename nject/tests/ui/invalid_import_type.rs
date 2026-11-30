use nject::{module, provider};

#[module]
struct First;

#[module]
struct Second;

#[provider]
struct Provider(#[import] (First, Second));

fn main() {}
