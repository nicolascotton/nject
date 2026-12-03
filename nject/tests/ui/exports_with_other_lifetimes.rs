use nject::{module, provider};
use std::cell::Cell;

#[module]
#[export(Cell<&'static str>, Cell::new("static"))]
struct StaticModule;

#[module]
#[export(Cell<&'prov str>, Cell::new(&self.0))]
struct ProvModule(String);

#[provider]
struct Provider(#[import] StaticModule, #[import] ProvModule);

fn main() {
    let provider = Provider(StaticModule, ProvModule(String::new()));
    // Unlike a shared reference, Cell is invariant in its argument.
    let _ = provider.iter::<Cell<&str>>().count();
}
