use nject::{init, injectable, module};

#[injectable]
#[module]
#[export(u8, 42)]
struct M;
type Same = M;

fn main() {
    let _: u8 = init!(M, Same);
}
