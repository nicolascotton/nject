use nject::{init, injectable, module, provider};

#[injectable]
struct Dep;

// The providers importing the module still find it.
#[injectable]
#[module]
#[export(u8 1)]
struct ConfigModule;

#[injectable]
#[provider]
struct Provider(#[import] ConfigModule);

// The provider and its `provide` method are still found.
#[injectable]
#[provider]
#[provide(u16 2)]
struct OtherProvider;

// The struct is still found.
#[injectable]
struct Service(#[inject(3 4)] u32);

// The provider, its `#[provide]`s and its scope are still found.
#[injectable]
#[provider]
#[provide(u16, 2)]
#[scope(#[provide(u8 1)] #[arg] u8)]
struct ScopedProvider;

#[injectable]
#[module]
#[export(u32, 5)]
struct ScopeModule;

// The provider, its `#[provide]`s and its scope are still found, its `#[arg]` and `#[import]`
// taken without their args.
#[injectable]
#[provider]
#[provide(u16, 2)]
#[scope(#[arg(1)] u8)]
#[scope(#[import(ScopeModule)] ScopeModule)]
struct ScopeArgsProvider;

// The provider and its `#[provide]`s are still found, without the scope it can't parse.
#[injectable]
#[provider]
#[provide(u16, 2)]
#[scope(#[arg])]
struct UnparsedScopeProvider;

fn main() {
    let provider: Provider = init!();
    let _: Dep = provider.provide();
    let _: Dep = OtherProvider.provide();
    let _: Option<Service> = None;
    let scoped: ScopedProvider = init!();
    let _: u16 = scoped.provide();
    let _: Dep = scoped.scope(1).provide();
    let with_args: ScopeArgsProvider = init!();
    let _: u16 = with_args.provide();
    let _: u32 = with_args.scope(1).provide();
    let _: u16 = UnparsedScopeProvider.provide();
}
