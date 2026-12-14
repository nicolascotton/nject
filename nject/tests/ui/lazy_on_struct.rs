use nject::{injectable, provider, Lazy};

struct Db;

#[injectable]
#[provider]
#[lazy(|| Db)]
struct Provider {
    db: Lazy<Db>,
}

fn main() {}
