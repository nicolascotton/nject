use nject::{injectable, provider, Lazy};

struct Db;

#[injectable]
#[provider]
#[scope(#[arg] #[lazy(|| Db)] Lazy<Db>)]
struct Provider;

fn main() {
    let _ = Lazy::<Db>::uninit();
}
