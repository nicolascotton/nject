use nject::{handler, provider};

struct Greet;

#[handler]
fn greet(_: Greet) {}

struct GreetLater;

#[handler]
async fn greet_later(_: GreetLater) {}

#[provider]
struct App;

fn main() {
    let _ = App.send(Greet);
    App.send_now(GreetLater);
}
