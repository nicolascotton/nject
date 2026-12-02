use nject::provider;

#[provider]
enum Provider {
    Dev,
    Prod,
}

fn main() {}
