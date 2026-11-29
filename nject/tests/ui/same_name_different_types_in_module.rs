mod db {
    pub struct Config(pub &'static str);
}

mod http {
    pub struct Config(pub &'static str);
}

#[nject::injectable]
#[nject::module]
#[export(db::Config, db::Config("db"))]
#[export(http::Config, http::Config("http"))]
pub struct Module;

fn main() {}
