use nject::provider;

#[provider]
struct Provider {
    #[lazy(|| 1)]
    value: i32,
}

fn main() {}
