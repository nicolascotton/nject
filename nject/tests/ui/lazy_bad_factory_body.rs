use nject::{Lazy, provider};

struct Db(i32);

#[provider]
struct Provider {
    #[lazy(|| Db("x"))]
    db: Lazy<Db>,
}

fn main() {}
