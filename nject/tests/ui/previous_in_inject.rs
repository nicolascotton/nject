use nject::{Previous, injectable};

#[injectable]
struct Port(#[inject(|port: Previous<u16>| port + 1)] u16);

#[nject::inject(|port: Previous<u16>| Self(port + 1))]
struct Other(u16);

fn main() {}
