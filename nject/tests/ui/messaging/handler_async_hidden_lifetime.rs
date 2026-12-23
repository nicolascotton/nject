use nject::{handler, injectable};

struct Config;

#[injectable]
struct Greeter<'a>(&'a Config);

struct Greet;

#[handler]
async fn greet(_: Greet, _greeter: Greeter) {}

fn main() {}
