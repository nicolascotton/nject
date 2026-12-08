use nject::{Injectable, Provider, injectable, provider};

struct Conn(u8);

#[injectable]
struct Db(#[inject(|conn: &Conn| conn.0)] u8);

// `db` gets the `#[provide]` field before it, else what the provider creating `App` gives.
#[injectable]
#[provider]
struct App {
    #[provide]
    #[inject(Conn(1))]
    conn: Conn,
    db: Db,
}

// A hand-written provider can't tell its sources apart from the values it injects.
struct HandWritten;

impl<'prov> Provider<'prov, u8> for HandWritten {
    fn provide(&'prov self) -> u8 {
        1
    }
}

fn main() {
    let _ = App::inject(&HandWritten);
}
