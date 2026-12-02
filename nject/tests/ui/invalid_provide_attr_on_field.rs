#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::provider;

#[provider]
struct Provider {
    #[provide(i32, 123)]
    value: i32,
}

fn main() {}
