use nject::module;

#[module]
#[export(u8, 1)]
struct Module<T = u8, U>(core::marker::PhantomData<(T, U)>);

fn main() {}
