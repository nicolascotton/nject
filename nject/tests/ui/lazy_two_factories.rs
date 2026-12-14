use nject::{provider, Lazy};

struct Db;

#[provider]
struct Provider {
    #[lazy(|| Db)]
    #[lazy(|| Db)]
    db: Lazy<Db>,
}

fn main() {}
