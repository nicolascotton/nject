#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::provider;

#[provider]
struct Provider;

fn main() {
    let _ = Provider.iter::<u8>().count();
}
