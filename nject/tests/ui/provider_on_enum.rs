#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::provider;

#[provider]
enum Provider {
    Dev,
    Prod,
}

fn main() {}
