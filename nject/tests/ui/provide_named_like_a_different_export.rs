use nject::{init, injectable, provider};

mod db {
    pub struct Config(pub &'static str);
}

mod http {
    pub struct Config(pub &'static str);

    #[nject::injectable]
    #[nject::module]
    #[export(Config, Config("http"))]
    pub struct HttpModule;
}

#[injectable]
#[provider]
// Merged with the export of `http::Config` by name: they must be the same type.
#[provide(db::Config, db::Config("db"))]
struct Provider(#[import] http::HttpModule);

fn main() {
    let _provider: Provider = init!();
}
