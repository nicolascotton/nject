#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::{injectable, module, provider};

#[injectable]
#[module]
#[export(u16, 5432)]
struct PortModule<'a>(&'a str);

#[provider]
struct Provider(#[import] PortModule);

fn main() {}
