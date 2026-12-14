use nject::provider;

// Asking for its own type without a source of it before: the type isn't injectable. The error
// doesn't suggest calling the provider's own `provide`, which would call the body back.
#[provider]
#[provide(u32, self.provide::<u32>() + 1)]
#[provide(u64, self.iter::<u64>().count() as u64 + u64::from(self.provide::<u8>()))]
struct Provider;

fn main() {
    let _ = Provider.provide::<u32>();
    let _ = Provider.provide::<u64>();
}
