use nject::{init, injectable, module};

#[injectable]
#[module]
#[export(&'prov str, &self.0)]
struct M(#[inject(String::from("local"))] String);

fn escape() -> &'static str {
    init! { let value: &str = M; }
    value
}

fn main() {}
