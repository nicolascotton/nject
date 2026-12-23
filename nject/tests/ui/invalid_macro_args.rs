use nject::{injectable, module, provider};

#[injectable(42)]
struct BadInjectable;

#[injectable]
struct BadEarlierInject(#[inject(3 4)] #[inject(5)] u8);

#[module(bogus)]
struct BadModule;

#[provider(bogus)]
struct BadProvider;

#[injectable]
#[module]
struct ValidModule;

#[provider]
struct BadImport(#[import(bogus)] ValidModule);

#[provider]
#[scope(#[arg(bogus)] u8)]
struct BadScopeArg;

#[provider]
#[scope(#[import(bogus)] ValidModule)]
struct BadScopeImport;

fn main() {}
