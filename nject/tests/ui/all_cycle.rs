use nject::{All, provider};

#[provider]
#[provide(u16, |all: All<u32>| all.count() as u16)]
#[provide(u32, |x: u16| u32::from(x))]
struct App;

fn main() {
    let _ = App.provide::<u16>();
}
