use nject::{init, injectable, provider};

pub struct Config(pub u8);

mod sub {
    use crate::Config;

    // Sources written on the same struct are merged by written type: the same type written with
    // two paths isn't merged.
    #[nject::injectable]
    #[nject::module]
    #[export(Config, Config(1))]
    #[export(crate::Config, Config(2))]
    pub struct Module;
}

#[injectable]
#[provider]
struct ModuleProvider(#[import] sub::Module);

#[provider]
#[provide(Config, Config(1))]
#[provide(crate::Config, Config(2))]
struct Provider;

fn main() {
    let _provider: ModuleProvider = init!();
    let _ = Provider;
}
