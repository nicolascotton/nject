use nject::module;

#[module]
#[export(&'static str, &self.0)]
struct Module(String);

fn main() {}
