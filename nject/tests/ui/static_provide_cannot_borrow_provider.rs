use nject::provider;

#[provider]
#[provide(&'static str, &self.0)]
struct Provider(String);

fn main() {}
