use nject::provider;

struct Greet;

#[provider]
struct App;

fn main() {
    App.send_now(Greet);
}
