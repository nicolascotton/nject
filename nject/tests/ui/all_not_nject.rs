use nject::provider;

// `All` must be nject's: another type with that name is qualified to be an ordinary input.
struct All<T>(T);

#[provider]
#[provide(u8, 1)]
#[provide(u16, |values: All<u8>| values.count() as u16)]
struct Provider;

fn main() {}
