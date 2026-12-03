use nject::{module, provider};

#[module]
#[export(&'prov str, &self.0)]
struct M(String);
type Borrowed<'a> = &'a M;
#[provider]
struct P<'a>(#[import] Borrowed<'a>);

fn main() {
    let escaped: &'static str = {
        let m = M(String::from("short"));
        P(&m).provide()
    };
    println!("{escaped}");
}
