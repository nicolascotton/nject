use nject::provider;

#[provider]
struct Provider {
    #[provide(i32, 123)]
    value: i32,
}

fn main() {}
