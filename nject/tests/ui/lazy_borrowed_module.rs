use nject::{Lazy, module, provider};

#[module]
struct Module(#[lazy(|id: &u32| id.to_string())] Lazy<String>);

// A module shared by different providers or scopes would cache the first one's id.
#[provider]
struct Root<'a>(#[provide] u32, #[import] &'a Module);

#[provider]
#[scope(#[arg] u32)]
#[scope(#[arg] #[import] &'scope Module)]
struct Scoped;

fn main() {}
