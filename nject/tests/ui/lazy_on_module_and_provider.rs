use nject::{Lazy, module, provider};

struct Db;

// Its lazy values would be created by the providers importing it, and by itself.
#[module]
#[provider]
struct Both {
    #[lazy(|| Db)]
    db: Lazy<Db>,
}

// Whatever the order of the attributes.
#[provider]
#[module]
struct Reversed {
    #[lazy(|| Db)]
    db: Lazy<Db>,
}

fn main() {}
