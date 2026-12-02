#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::module;

#[module]
#[export(u8, 1)]
struct Module<T = u8, U>(core::marker::PhantomData<(T, U)>);

fn main() {}
