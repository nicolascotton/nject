#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::{injectable, module, provider};

#[injectable]
#[module]
#[export(Option<T>, None)]
struct OptionModule<T, U = u8>(
    #[inject(core::marker::PhantomData)] core::marker::PhantomData<(T, U)>,
);

#[injectable]
#[provider]
struct Provider(#[import] OptionModule<u8, u16, u32>);

fn main() {}
