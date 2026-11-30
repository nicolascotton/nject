use nject::{injectable, module, provider};

#[injectable]
struct Dep;

#[injectable]
#[module]
struct Module<T> {
    // Doesn't use `T`: the provider finds the module by its definition, whatever its args.
    #[export]
    dep: Dep,
    #[inject(core::marker::PhantomData)]
    marker: core::marker::PhantomData<T>,
}

#[injectable]
#[provider]
struct Provider(#[import] Module<u8>, #[import] Module<u16>);

#[injectable]
#[provider]
#[scope(#[import] Module<u16>)]
struct ScopedProvider(#[import] Module<u8>);

fn main() {}
