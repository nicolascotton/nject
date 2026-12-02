#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::{injectable, module};

#[injectable]
struct Dep;

#[injectable]
#[module]
struct Module {
    #[export(Dep, Dep)]
    dep: Dep,
}

fn main() {}
