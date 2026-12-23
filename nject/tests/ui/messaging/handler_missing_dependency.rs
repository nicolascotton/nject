use nject::{handler, provider};

struct Config;

struct Greet;

#[handler]
fn greet(_: Greet, _config: &Config) {}

struct GreetLater;

#[handler]
async fn greet_later(_: GreetLater, _config: &Config) {}

#[provider]
struct App;

fn main() {
    App.send_now(Greet);
    let _ = App.send(GreetLater);
}
