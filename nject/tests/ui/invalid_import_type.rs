#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::{module, provider};

#[module]
struct First;

#[module]
struct Second;

#[provider]
struct Provider(#[import] (First, Second));

fn main() {}
