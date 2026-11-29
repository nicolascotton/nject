use nject::{init, injectable, provider};

#[injectable]
#[provider]
struct Provider;

fn main() {
    init! {
        let first: Provider
        let second: Provider;
    }
}
