use nject::provider;

struct NotAModule;

#[provider]
struct Root(#[import] NotAModule);

fn main() {}
