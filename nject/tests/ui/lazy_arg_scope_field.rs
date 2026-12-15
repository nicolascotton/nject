use nject::{Lazy, provider};

struct Db;

// The caller gives an arg to the scope method: its value isn't created by the scope.
#[provider]
#[scope(#[arg] #[lazy(|| Db)] Lazy<Db>)]
struct Provider;

fn main() {}
