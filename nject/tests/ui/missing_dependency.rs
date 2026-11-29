use nject::{injectable, provider};

struct Config;

#[injectable]
struct Service {
    config: Config,
}

#[provider]
struct Provider;

fn main() {
    let _service: Service = Provider.provide();
}
