use nject::{injectable, provider};

#[injectable]
struct Len(#[inject(|s: String| s.len())] usize);

#[provider]
#[provide(u64, self.provide::<Len>().0 as u64)]
#[provide(String, self.provide::<u64>().to_string())]
struct ThroughInjectable;

fn main() {
    let _ = ThroughInjectable.provide::<u64>();
}
