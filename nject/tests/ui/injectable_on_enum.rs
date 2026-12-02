#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::injectable;

#[injectable]
enum Mode {
    Fast,
    Safe,
}

fn main() {}
