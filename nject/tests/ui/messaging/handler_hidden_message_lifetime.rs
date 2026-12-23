use nject::handler;

struct Rename<'a>(&'a str);

#[handler]
fn rename(message: Rename) -> usize {
    message.0.len()
}

fn main() {}
