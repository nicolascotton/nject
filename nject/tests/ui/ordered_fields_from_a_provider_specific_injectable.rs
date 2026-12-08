use nject::{Injectable, injectable, provider};

struct Conn(u8);
struct Special(u8);

#[provider]
struct Outer;

// Injectable from `Outer` only.
impl<'prov> Injectable<'prov, Outer> for Special {
    fn inject(_: &'prov Outer) -> Self {
        Special(1)
    }
}

// `special` is created by the temporary provider of `App`, not by `Outer`.
#[injectable]
#[provider]
struct App {
    #[provide]
    #[inject(Conn(1))]
    conn: Conn,
    special: Special,
}

fn main() {
    let _app: App = Outer.provide();
}
