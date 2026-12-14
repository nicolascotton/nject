use nject::provider;

#[provider]
#[provide(u8, 2)]
#[provide(u32, |x: Previous<u8>| x.into())]
struct App;

fn main() {}
