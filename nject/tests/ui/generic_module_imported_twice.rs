#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::{injectable, module, provider};

#[injectable]
#[module]
#[export(Option<T>, None)]
struct OptionModule<T>(#[inject(core::marker::PhantomData)] core::marker::PhantomData<T>);

// The same module, written differently.
#[injectable]
#[provider]
struct Provider(#[import] OptionModule<u8>, #[import] OptionModule::<u8,>);

fn main() {}
