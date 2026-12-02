use nject::{init, injectable, module, provider};

#[injectable]
#[module]
#[export(&'static str, "nject")]
struct NameModule;

#[injectable]
#[module]
#[export(usize, self.0.len())]
struct LenModule<'a>(&'a str);

#[injectable]
#[provider]
struct Provider(#[import] LenModule<'static>);

fn main() {
    let _provider: Provider = init!(NameModule, LenModule<'static>);
}
