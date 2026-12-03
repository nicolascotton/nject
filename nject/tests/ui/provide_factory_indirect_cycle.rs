use nject::{injectable, provider};

#[injectable]
struct A(B);

struct B;

// Creating `B` requires an `A`, which requires a `B`.
#[provider]
#[provide(B, |_a: A| B)]
struct P;

fn main() {
    let _ = P.provide::<A>();
}
