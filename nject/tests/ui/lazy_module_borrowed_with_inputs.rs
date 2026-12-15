use nject::{Lazy, module, provider};

struct Db(u32);

// A module imported by reference may be shared by providers giving different dependencies: its
// lazy values can't be created from those of one of them.
#[module]
struct DbModule {
    #[lazy(|port: u32| Db(port))]
    db: Lazy<Db>,
}

#[provider]
#[provide(u32, 5432)]
struct Provider<'a>(#[import] &'a DbModule);

fn main() {
    let module = DbModule { db: Lazy::uninit() };
    let _ = Provider(&module).provide::<&Db>();
}
