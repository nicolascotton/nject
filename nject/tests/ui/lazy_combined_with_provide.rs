use nject::{provider, Lazy};

struct Db;

#[provider]
struct Provider {
    #[provide]
    #[lazy]
    db: Lazy<Db>,
}

fn main() {}
