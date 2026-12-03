use nject::provider;

// The factory input is only given by the scope: the provider can't give a `String`.
#[provider]
#[provide(String, |v: &u8| v.to_string())]
#[scope(#[arg] u8)]
struct P;

fn main() {
    let _ = P.provide::<String>();
}
