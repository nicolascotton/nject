use nject::{injectable, provider};

struct Conn(u8);
struct Missing;

#[injectable]
struct Db(#[inject(|_missing: &Missing| 1)] u8);

// `db` is created by the temporary provider of `App`: the fields before it, then `Outer`.
#[injectable]
#[provider]
struct App {
    #[provide]
    #[inject(Conn(1))]
    conn: Conn,
    db: Db,
}

#[provider]
struct Outer;

struct RequestId(u8);

// `Db` is created by the temporary provider of the scope: its `RequestId`, then `Root`.
#[injectable]
#[provider]
#[scope(#[arg] RequestId)]
#[scope(Db)]
struct Root;

fn main() {
    let _app: App = Outer.provide();
    let _scope = Root.scope(RequestId(1));
}
