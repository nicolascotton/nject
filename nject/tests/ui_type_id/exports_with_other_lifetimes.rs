#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::{init, injectable, module, provider};

#[injectable]
#[module]
#[export(&'static str, "static")]
struct StaticModule;

#[injectable]
#[module]
#[export(&'prov str, "prov")]
struct ProvModule;

#[injectable]
#[provider]
struct Provider(#[import] StaticModule, #[import] ProvModule);

fn main() {
    let provider: Provider = init!();
    let _ = provider.iter::<&str>().count();
}
