use nject::provider;
use std::sync::LazyLock;

// std's `LazyLock` is spelled like nject's: the field still needs nject's cache.
#[provider]
struct Provider {
    #[lazy(|| 1)]
    value: LazyLock<i32>,
}

fn main() {}
