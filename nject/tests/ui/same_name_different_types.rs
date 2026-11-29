use nject::{init, injectable, provider};

mod db {
    pub struct Config(pub &'static str);

    #[nject::injectable]
    #[nject::module]
    #[export(Config, Config("db"))]
    pub struct DbModule;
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
struct Provider(#[import] db::DbModule, #[import] http::HttpModule);

fn main() {
    let _provider: Provider = init!();
}
