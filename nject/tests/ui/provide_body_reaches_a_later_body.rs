use nject::{injectable, provider};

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

fn main() {
    let _ = ThroughBorrow(&Config(1)).provide::<u32>();
}
