use nject::provider;

#[provider]
#[provide(u8, 1)]
#[provide(u16, |values: All<u8>| values.count() as u16)]
struct Provider;

fn main() {}
