#![deny(unused_must_use)]
use nject::{injectable, module, provider};

#[injectable]
#[module]
#[export(u8, 1)]
struct Module;

#[provider]
struct Provider(#[import] Module);

fn main() {
    let provider = Provider(Module);
    // Iterators are lazy: an unused one creates no value.
    provider.iter::<u8>();
}
