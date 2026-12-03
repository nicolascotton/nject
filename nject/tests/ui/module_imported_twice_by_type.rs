use nject::{injectable, module, provider};

#[injectable]
#[module]
#[export(u8, 1)]
pub struct NumberModule;

#[injectable]
#[module]
#[export(u16, 2)]
struct OtherModule;

// The names differ, but not the types.
type Alias = NumberModule;
mod renamed {
    pub use super::NumberModule as Renamed;
}

#[injectable]
#[provider]
struct ThroughAlias(#[import] NumberModule, #[import] OtherModule, #[import] Alias);

#[injectable]
#[provider]
struct ThroughReExport(#[import] renamed::Renamed, #[import] NumberModule);

// A scope can't import a module of its provider either.
#[injectable]
#[provider]
#[scope(#[import] Alias)]
struct ThroughScope(#[import] NumberModule);

fn main() {}
