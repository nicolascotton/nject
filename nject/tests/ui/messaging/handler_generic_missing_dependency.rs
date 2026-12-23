use nject::{handler, provider};

struct Repository<T>(Vec<T>);

struct Save<T>(T);

#[handler]
fn save<T: Clone>(message: Save<T>, repository: &Repository<T>) -> usize {
    let _ = message.0.clone();
    repository.0.len()
}

#[provider]
struct App(#[provide] Repository<u8>);

struct NotClone;

fn main() {
    let app = App(Repository(vec![]));
    app.send_now(Save(1_u8));
    app.send_now(Save("no repository"));
    app.send_now(Save(NotClone));
}
