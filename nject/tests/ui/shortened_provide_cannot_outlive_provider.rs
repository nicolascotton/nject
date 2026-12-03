use nject::provider;

#[provider]
struct Provider(#[provide] String);

fn main() {
    // A provided reference can be shortened, never extended.
    let escaped: &'static String = {
        let provider = Provider(String::from("short"));
        provider.provide()
    };
    println!("{escaped}");
}
