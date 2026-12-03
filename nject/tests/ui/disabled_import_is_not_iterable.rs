use nject::{module, provider};

#[module]
#[export(u16, 1)]
struct M;

#[provider]
struct Root(#[cfg(any())] #[import] M, #[provide] u8);

fn main() {
    let _ = Root(0).iter::<u16>();
}
