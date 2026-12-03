use nject::provider;

#[provider]
#[provide(String, |v: &u8| v.to_string())]
#[scope(#[arg] u8)]
struct P;

fn main() {
    let _ = P.provide::<String>();
}
