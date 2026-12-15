use nject::provider;

struct Db;

// Not named `Lazy` or `LazyLock`.
#[provider]
struct Provider {
    #[lazy(|| Db)]
    db: Option<Db>,
}

// Named like one, but not nject's.
#[provider]
struct StdProvider {
    #[lazy(|| Db)]
    db: std::sync::LazyLock<Db>,
}

fn main() {}
