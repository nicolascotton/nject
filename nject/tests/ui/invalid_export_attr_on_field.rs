use nject::{injectable, module};

#[injectable]
struct Dep;

#[injectable]
#[module]
struct Module {
    #[export(Dep, Dep)]
    dep: Dep,
}

fn main() {}
