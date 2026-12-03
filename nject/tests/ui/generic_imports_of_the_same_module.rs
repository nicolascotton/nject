use nject::{module, provider};

#[module]
#[export(u8, 1)]
struct NumberModule;

#[provider]
struct Pair<A, B>(#[import] A, #[import] B);

fn main() {
    // Generic imports are checked where the provider is used, with its generic args.
    let pair = Pair(NumberModule, NumberModule);
    let _ = pair.provide::<u8>();
}
