use nject::{injectable, provider};

// Each body reaches the other: one of them reaches a body written after it.
#[provider]
#[provide(u64, self.provide::<String>().len() as u64)]
#[provide(String, self.provide::<u64>().to_string())]
struct Direct;

#[injectable]
struct Len(#[inject(|s: String| s.len())] usize);

// Through the factory input of an injectable.
#[provider]
#[provide(u64, self.provide::<Len>().0 as u64)]
#[provide(String, self.provide::<u64>().to_string())]
struct ThroughInjectable;

// Through iteration, even without a cycle: the body of `String` could reach the body of `u64`.
#[provider]
#[provide(u64, self.iter::<String>().count() as u64)]
#[provide(String, self.provide::<u8>().to_string())]
#[provide(u8, 1)]
struct ThroughIteration;

pub struct Config(u32);

#[injectable]
struct ConfigValue(#[inject(|c: &Config| c.0)] u32);

#[nject::module]
#[injectable]
#[export(u8, 7)]
struct Seven;

#[injectable]
#[provider]
struct Holder {
    #[import]
    seven: Seven,
    value: ConfigValue,
}

// Through a long reference, given for the borrow of the struct's temporary provider.
#[provider]
#[provide(u32, self.provide::<Holder>().value.0 + 1)]
#[provide(&'a Config, self.config())]
struct ThroughBorrow<'a>(&'a Config);

impl<'a> ThroughBorrow<'a> {
    fn config(&self) -> &'a Config {
        self.0
    }
}

fn main() {}
