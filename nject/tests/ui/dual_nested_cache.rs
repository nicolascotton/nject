use nject::{Lazy, module, provider};

#[module]
struct Child(#[lazy(|n: u32| n.to_string())] Lazy<String>);

#[module]
struct Middle(#[import] #[export] Child);

#[provider]
#[module]
#[provide(u32, 1)]
struct Parent(#[import] #[export] Middle);

#[provider]
#[provide(u32, 9)]
struct Root(#[import] Parent);

fn main() {
    let app = Root(Parent(Middle(Child(Lazy::uninit()))));
    let _ = app.0.provide::<&String>();
    let _ = app.provide::<&String>();
}
