use nject::{Lazy, provider};

struct Db(i32);
struct Repo(i32);

// The lazy input must keep the limit from the calling body's view.
#[provider]
struct Root {
    #[lazy(|| Db(self.provide::<&Repo>().0))]
    db: Lazy<Db>,
    #[lazy(|db: &Db| Repo(db.0))]
    repo: Lazy<Repo>,
}

fn main() {
    let root = Root { db: Lazy::uninit(), repo: Lazy::uninit() };
    let _ = root.provide::<&Db>();
}
