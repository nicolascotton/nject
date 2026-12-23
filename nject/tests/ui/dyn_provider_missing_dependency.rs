use nject::{Provider as Provide, injectable, provider};

struct Missing;

#[injectable]
struct Service<'a> {
    _factory: &'a dyn Provide<'a, Missing>,
}

#[provider]
struct App;

fn main() {
    let _: Service = App.provide();
}
