#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::{init, injectable, provider};

#[injectable]
#[provider]
struct Provider;

fn main() {
    init! {
        let first: Provider
        let second: Provider;
    }
}
