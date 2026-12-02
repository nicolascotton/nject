#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::{injectable, module, provider};

#[injectable]
#[module]
#[export(u8, 1)]
struct NumberModule;

#[injectable]
#[provider]
struct Provider<'a>(#[import] NumberModule, #[import] &'a NumberModule);

#[injectable]
#[provider]
#[scope(#[import] NumberModule)]
struct ScopedProvider(#[import] NumberModule);

fn main() {}
