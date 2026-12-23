# nject

[![CI](https://github.com/nicolascotton/nject/actions/workflows/rust.yml/badge.svg)](https://github.com/nicolascotton/nject/actions/workflows/rust.yml)
[![crates.io](https://img.shields.io/crates/v/nject.svg)](https://crates.io/crates/nject)
[![docs.rs](https://docs.rs/nject/badge.svg)](https://docs.rs/nject)

**Compile-time dependency injection for Rust.** Declare dependencies as ordinary
struct fields. `nject` generates the code to build the type you ask for, and Rust
checks that the dependencies exist and the borrows are valid.

No runtime registry or heap allocation is required. `no_std` works out of the box.

## Installation

**v1 is unreleased and requires nightly Rust, 1.103.0-nightly or later.** It uses unstable
features, which any nightly can change: it was last tested with `nightly-2026-12-22`. For
the published crate, see the [release documentation](https://docs.rs/nject/latest/nject/).

To try v1 from a local checkout, point your application at the `nject` subdirectory:

```toml
[dependencies]
nject = { path = "../nject/nject" }
```

Run the example below with `cargo +nightly run`. Your crate needs no feature gates.

## Quick start

A handler needs a user service. The service needs a shared directory. Ask the
application for the handler and let `nject` fill in the rest.

```rust
use nject::{injectable, provider};
use std::collections::HashMap;

type Directory = HashMap<u64, String>;

#[injectable]
struct UserService<'a> {
    directory: &'a Directory,
}

#[injectable]
struct Handler<'a> {
    users: UserService<'a>,
}

#[provider]
struct App {
    #[provide]
    directory: Directory,
}

fn main() {
    let app = App {
        directory: Directory::from([(42, "Ada".into())]),
    };
    let handler: Handler = app.provide();

    assert_eq!(handler.users.directory[&42], "Ada");
}
```

- `#[provider]` gives `App` a `provide()` method. The return type tells it what to build.
- `#[injectable]` builds a fresh `Handler` and `UserService` on each call.
- `#[provide]` on `directory` supplies `&Directory`. Every handler borrows the same map.

## Compose modules

A module chooses what the rest of the application can request. Here two instances
of `UsersApi` export their endpoint URLs but keep their hosts private.

```rust
use nject::{module, provider};

#[module]
#[export(&str, self.0)]
struct Host(&'static str);

#[module]
#[export(String, |host: &str| format!("https://{host}/users"))]
struct UsersApi(#[import] Host);

#[provider]
struct App(#[import] UsersApi, #[import] UsersApi);

fn main() {
    let app = App(UsersApi(Host("backup.example")), UsersApi(Host("api.example")));

    assert_eq!(app.provide::<String>(), "https://api.example/users");
    assert_eq!(
        app.iter::<String>().collect::<Vec<_>>(),
        ["https://backup.example/users", "https://api.example/users"],
    );
}
```

The `#[export]` factory on `UsersApi` gets its `&str` from the `Host` it imports.
Add `#[export]` to the `#[import]` field to forward the host's exports to `App`.
The modules and the application can live in separate crates.

When several sources supply the same type, **`provide()` picks the last match**.
`iter()` visits them all, starting with module exports in import order, then the
provider's own values. An injectable constructor is the fallback for `provide()`.

## Control how values are shared

| What you need | What to write |
| --- | --- |
| A fresh `T` on each request | `#[injectable]` on `T` |
| A shared `&T` | `#[provide]` on a provider field or `#[export]` on a module field |
| A shared `&T` built on first use | `#[lazy]` on a `Lazy<T>` field, or `LazyLock<T>` to share across threads |
| A fresh value for each scope | `#[scope(T)]` on the provider |
| A value passed in when creating a scope | `#[scope(#[arg] T)]` on the provider |
| A custom constructor | `#[inject(...)]` on a type or field, or `#[provide(T, ...)]` on a provider |

For example, give each request its own ID and share one lazily built client:

```rust
use nject::{Lazy, init, injectable, provider};

struct RequestId(u64);
struct Client { base_url: String }

#[injectable]
#[provider]
#[scope(#[arg] RequestId)]
struct App {
    #[lazy(|| Client { base_url: "https://api.example".into() })]
    client: Lazy<Client>,
}

fn main() {
    let app: App = init!();
    let first = app.scope(RequestId(1));
    let second = app.scope(RequestId(2));

    assert_eq!(first.provide::<&RequestId>().0, 1);
    assert_eq!(second.provide::<&RequestId>().0, 2);

    assert!(!app.client.is_initialized());
    let client: &Client = first.provide();
    assert_eq!(client.base_url, "https://api.example");
    assert!(std::ptr::eq(client, second.provide::<&Client>()));
}
```

`init!()` builds an injectable provider from scratch. The client belongs to `App`,
so both scopes borrow it. `Lazy<T>` is single-threaded; use `LazyLock<T>` for a provider
shared between threads.

## Handle messages

With the `messaging` feature, mark a function `#[handler]` to make it handle the
message it takes first. A provider's `send(message)` creates the function's other
arguments, then calls it, and returns what it returns: a future, for an `async fn`.

An event can have any number of `#[subscriber]` functions, which modules and providers
list with `#[subscribe(..)]`: `publish(&event)` runs those of the imported modules, in
import order, then the provider's own. See [messaging][messaging].

## Further reading

- [Guide][guide] · Factories, trait objects, `All<T>`, `Previous<T>`, scopes, and lifetimes
- [Messaging][messaging] · Send messages and publish events to functions, with the `messaging` feature
- [Axum][axum] and [Actix Web][actix] · Inject services into request handlers
- [Leptos][leptos] · Share a provider across components
- [Publish/subscribe][pubsub] · Dispatch a message to multiple subscribers
- [Benchmarks][bench] · Compare generated code with handwritten Rust

[MIT license][license]

[guide]: https://github.com/nicolascotton/nject/blob/v1.0.0-alpha.1/nject/docs/guide.md
[messaging]: https://github.com/nicolascotton/nject/blob/v1.0.0-alpha.1/nject/docs/messaging.md
[axum]: https://github.com/nicolascotton/nject/tree/v1.0.0-alpha.1/examples/axum
[actix]: https://github.com/nicolascotton/nject/tree/v1.0.0-alpha.1/examples/actix
[leptos]: https://github.com/nicolascotton/nject/tree/v1.0.0-alpha.1/examples/leptos
[pubsub]: https://github.com/nicolascotton/nject/tree/v1.0.0-alpha.1/examples/pubsub
[bench]: https://github.com/nicolascotton/nject/tree/v1.0.0-alpha.1/examples/benchmark
[license]: https://github.com/nicolascotton/nject/blob/v1.0.0-alpha.1/LICENSE
