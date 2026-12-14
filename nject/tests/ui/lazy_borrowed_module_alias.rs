use nject::{Lazy, module, provider};

#[module]
struct Module(#[lazy] Lazy<u32>);

type Shared<'a> = &'a Module;

#[provider]
#[provide(u32, 1)]
struct Root<M>(#[import] M);

fn main() {
    let module = Module(Lazy::uninit());
    let root: Root<Shared<'_>> = Root(&module);
    let _ = root.provide::<&u32>();
}
