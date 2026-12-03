use nject::{module, provider};

#[module]
#[export(u8, 1)]
struct Module;

type Base = u8;

#[provider]
#[provide(u8, |base: Base| base + 1)]
struct P(#[import] Module);

fn main() {
    let _ = P(Module).provide::<u8>();
}
