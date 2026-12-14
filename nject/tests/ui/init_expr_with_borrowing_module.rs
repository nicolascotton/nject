use nject::{init, injectable, module, provider};

#[injectable]
struct Config(#[inject(5432)] u16);

#[injectable]
#[module]
struct ConfigModule {
    #[export]
    config: Config,
}

#[injectable]
#[module]
#[export(u16, self.0.0)]
struct PortModule<'a>(&'a Config);

#[injectable]
#[provider]
struct Provider<'a>(#[import] PortModule<'a>);

fn main() {
    let provider: Provider = init!(ConfigModule, PortModule<'_>);
    let _ = provider.provide::<u16>();
}
