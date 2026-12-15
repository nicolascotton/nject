use nject::{Previous, provider};

#[provider]
#[provide(u8, 2)]
#[provide(u32, |x: Previous<u8>| x.into())]
struct App;

#[provider]
#[provide(u8, 2)]
struct Cache(#[lazy(|x: Previous<u8>| u32::from(x))] nject::Lazy<u32>);

fn main() {}
