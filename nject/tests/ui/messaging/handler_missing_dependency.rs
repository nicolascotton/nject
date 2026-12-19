use nject::{handler, provider};

struct Config;

struct Greet;

#[handler]
fn greet(_: Greet, _config: &Config) {}

#[provider]
struct App;

fn main() {
    App.send(Greet);
}
