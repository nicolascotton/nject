use nject::{injectable, module, Lazy};

struct Db;

#[injectable]
#[module]
struct Module {
    #[export]
    #[lazy(|| Db)]
    db: Lazy<Db>,
}

fn main() {}
