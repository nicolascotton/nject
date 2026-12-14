use nject::{Lazy, provider};

struct Db(i32);
struct Pool(i32);

// Each factory needs the other's value.
#[provider]
struct Provider {
    #[lazy(|db: &Db| Pool(db.0))]
    pool: Lazy<Pool>,
    #[lazy(|pool: &Pool| Db(pool.0))]
    db: Lazy<Db>,
}

fn main() {
    let provider = Provider { pool: Lazy::uninit(), db: Lazy::uninit() };
    let _ = provider.provide::<&Pool>();
}
