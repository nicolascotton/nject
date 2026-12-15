use nject::{Lazy, provider};

struct Db(u32);
struct Repo(u32);

// Lazy values requesting each other through their factory inputs.
#[provider]
struct Provider {
    #[lazy(|repo: &Repo| Db(repo.0))]
    db: Lazy<Db>,
    #[lazy(|db: &Db| Repo(db.0))]
    repo: Lazy<Repo>,
}

fn main() {
    let provider = Provider { db: Lazy::uninit(), repo: Lazy::uninit() };
    let _ = provider.provide::<&Db>();
}
