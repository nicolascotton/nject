use nject::{Lazy, module, provider};

#[module]
struct Child(#[lazy(|n: u32| n.to_string())] Lazy<String>);

#[module]
#[provider]
#[provide(u32, 1)]
struct Parent<M>(#[import] #[export] M);

#[provider]
#[provide(u32, 9)]
struct Root<M>(#[import] M);

fn main() {
    let app = Root(Parent(Child(Lazy::uninit())));
    let _ = app.0.provide::<&String>();
    let _ = app.provide::<&String>();
}
