use nject::{Lazy, init, injectable, provider};

#[injectable]
struct Db(#[inject(9)] i32);

struct Repo(i32);

#[injectable]
#[provider]
struct Provider {
    #[lazy(|| Db(7))]
    db: Lazy<Db>,
    #[inject(|db: &Db| Repo(db.0))]
    repo: Repo,
}

fn main() {
    let _provider: Provider = init!();
}
