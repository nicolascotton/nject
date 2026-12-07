use nject::{init, injectable, module, provider};

#[injectable]
#[module]
// Nothing provides the `u8`.
#[export(u16, |x: u8| u16::from(x))]
struct Module;

#[injectable]
#[provider]
#[provide(u16, 3)]
struct Provider(#[import] Module);

fn main() {
    let provider: Provider = init!();
    // The error mentions the missing dependency, not only a missing source of `u16`.
    let _ = provider.iter::<u16>().count();
}
