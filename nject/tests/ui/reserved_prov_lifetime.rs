use nject::{inject, injectable, module, provider};

struct Dep;

#[injectable]
struct Facade<'prov>(&'prov Dep);

#[module]
struct Module<'prov>(#[export] &'prov Dep);

#[provider]
struct Provider<'prov>(#[provide] &'prov Dep);

#[inject(Self(&Dep))]
struct Injected<'prov>(&'prov Dep);

fn main() {}
