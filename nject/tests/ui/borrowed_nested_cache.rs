use nject::{module, provider, Lazy};

#[module]
struct Child(#[lazy(|n: u32| n.to_string())] Lazy<String>);

#[module]
struct Parent(#[import] #[export] Child);

#[provider]
#[provide(u32, 1)]
struct App<'a>(#[import] &'a Parent);

fn main() {}
