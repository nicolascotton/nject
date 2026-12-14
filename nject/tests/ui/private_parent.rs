use nject::{module, Provider, Iterable};

#[module]
#[export(u32, 42)]
struct Child;

#[module]
struct Parent(#[import] Child);

fn main() {
    let parent = Parent(Child);
    let _: u32 = Provider::provide(&parent);
    let _: Vec<u32> = Iterable::iter(&parent).collect();
}
