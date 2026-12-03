use nject::provider;

type Base = u8;

// The factory input is the type that the factory gives.
#[provider]
#[provide(u8, |base: Base| base + 1)]
struct P;

fn main() {
    let _ = P.provide::<u8>();
}
