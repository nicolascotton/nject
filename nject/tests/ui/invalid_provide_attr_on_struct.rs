#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::provider;

#[provider]
#[provide(i32)]
struct Provider;

fn main() {}
