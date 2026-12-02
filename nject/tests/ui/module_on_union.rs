#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::module;

#[module]
union Module {
    a: u32,
    b: f32,
}

fn main() {}
