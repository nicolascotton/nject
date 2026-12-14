use nject::provider;

#[provider]
#[provide(u64, self.iter::<String>().count() as u64)]
#[provide(String, self.provide::<u64>().to_string())]
struct ThroughIteration;

fn main() {
    let _ = ThroughIteration.provide::<u64>();
}
