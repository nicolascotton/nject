use nject::{injectable, provider};

#[injectable]
struct A(B);

struct B;

#[provider]
#[provide(B, |_a: A| B)]
struct P;

fn main() {
    let _ = P.provide::<A>();
}
