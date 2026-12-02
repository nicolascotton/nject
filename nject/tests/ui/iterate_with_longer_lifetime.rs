#![feature(gca_min_const_items, gca_const_items)]
#![allow(incomplete_features)]
use nject::{injectable, module, provider};

trait Greeter {
    fn greet(&self) -> &str;
}

struct Borrowed<'a>(&'a str);

impl Greeter for Borrowed<'_> {
    fn greet(&self) -> &str {
        self.0
    }
}

#[module]
#[export(&'prov dyn Greeter, &self.0)]
struct Module<'a>(Borrowed<'a>);

#[injectable]
#[provider]
struct Provider<'a>(#[import] Module<'a>);

fn main() {
    let leaked: &'static dyn Greeter = {
        let name = String::from("freed");
        let provider = Provider(Module(Borrowed(&name)));
        provider.iter::<&'static dyn Greeter>().next().unwrap()
    };
    let _ = leaked.greet();
}
