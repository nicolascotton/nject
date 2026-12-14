use nject::{module, provider};

#[module]
#[export(u32, 42)]
struct Child;
#[module]
struct Parent(#[import] Child);
#[provider]
struct App(#[import] Parent);

fn main() {
    let _ = App(Parent(Child)).provide::<u32>();
}
