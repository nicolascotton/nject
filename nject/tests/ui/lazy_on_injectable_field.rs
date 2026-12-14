use nject::{injectable, Lazy};

struct Db;

#[injectable]
struct Service {
    #[lazy(|| Db)]
    db: Lazy<Db>,
}

fn main() {}
