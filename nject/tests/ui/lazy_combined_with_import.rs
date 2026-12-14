use nject::{provider, Lazy};

struct Db;

#[provider]
struct Provider {
    #[import]
    #[lazy(|| Db)]
    db: Lazy<Db>,
}

fn main() {}
