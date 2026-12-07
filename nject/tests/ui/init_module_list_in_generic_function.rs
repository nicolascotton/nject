use nject::{init, injectable, module};

#[injectable]
#[module]
#[export(u8, 42)]
struct M<T>(#[inject(core::marker::PhantomData)] core::marker::PhantomData<T>);

// In a generic function, the listed modules can't use its generic params: choosing between their
// exports needs their types.
fn value<T>() -> u8 {
    init!(M<T>)
}

fn main() {
    let _ = value::<String>();
}
