#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::{init, injectable, module, provider};

struct NotInjectable;

#[injectable]
struct Facade(NotInjectable);

#[injectable]
#[module]
#[export(u8, 1)]
struct Module;

#[injectable]
#[provider]
struct Provider(#[import] Module);

fn main() {
    let provider: Provider = init!();
    let _ = provider.provide::<Facade>();
}
