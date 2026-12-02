#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::{init, injectable, module, provider};

#[injectable]
#[module]
#[export(u16, 1)]
struct Module;

#[injectable]
#[provider]
struct Provider(#[import] Module);

fn main() {
    let provider: Provider = init!();
    let _ = provider.iter::<u8>().count();
}
