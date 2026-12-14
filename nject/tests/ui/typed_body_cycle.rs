use nject::provider;

#[provider]
#[provide(u64, self.provide::<String>().len() as u64)]
#[provide(String, self.provide::<u64>().to_string())]
struct Direct;

fn main() {
    let _ = Direct.provide::<u64>();
}
