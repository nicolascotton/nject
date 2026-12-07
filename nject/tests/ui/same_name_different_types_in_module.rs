use nject::{init, injectable, provider};

mod db {
    pub struct Config(pub &'static str);
}

mod http {
    pub struct Config(pub &'static str);
}

// Written on the same struct, the two types are told apart by their paths.
#[nject::injectable]
#[nject::module]
#[export(db::Config, db::Config("db"))]
#[export(http::Config, http::Config("http"))]
pub struct Module;

#[injectable]
#[provider]
// Another struct gives a `Config`: every source named `Config` is merged by name.
#[provide(db::Config, db::Config("provided"))]
struct Provider(#[import] Module);

fn main() {
    let _provider: Provider = init!();
}
