# nject

[![CI](https://github.com/nicolascotton/nject/actions/workflows/rust.yml/badge.svg)](https://github.com/nicolascotton/nject/actions/workflows/rust.yml)
[![crates.io](https://img.shields.io/crates/v/nject.svg)](https://crates.io/crates/nject)
[![docs.rs](https://docs.rs/nject/badge.svg)](https://docs.rs/nject)

**Compile-time dependency injection for Rust.** Declare dependencies as ordinary
struct fields. `nject` generates the code to build the type you ask for, and Rust
checks that the dependencies exist and the borrows are valid.

No runtime registry or heap allocation is required: the generated code is what you
would write by hand, as the [benchmarks][bench] show. `no_std` is supported (see
[Installation](#installation)).

## Installation

```toml
[dependencies]
nject = "0.7"
```

`nject` works on stable Rust, from 1.88. Its `std` feature, on by default, only adds
`LazyLock`: without it (`default-features = false, features = ["macro"]`), `nject`
is `no_std`.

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

A module chooses what the rest of the application can request. Here two API modules
export their endpoint URLs, built from the host that a third module exports.

```rust
use nject::{init, injectable, module, provider};

#[injectable]
#[module]
#[export(&'prov str, "api.example")]
struct Host;

#[injectable]
#[module]
#[export(String, |host: &str| format!("https://{host}/users"))]
struct UsersApi;

#[injectable]
#[module]
#[export(String, |host: &str| format!("https://{host}/orders"))]
struct OrdersApi;

#[injectable]
#[provider]
struct App(#[import] Host, #[import] UsersApi, #[import] OrdersApi);

fn main() {
    let app: App = init!();

    assert_eq!(app.provide::<String>(), "https://api.example/orders");
    assert_eq!(
        app.iter::<String>().collect::<Vec<_>>(),
        ["https://api.example/users", "https://api.example/orders"],
    );
}
```

The `#[export]` factories get their `&str` from `App`, which gets it from `Host`.
A module can also keep types private and still let the application inject them, and
the modules and the application can live in separate crates.

When several sources supply the same type, **`provide()` picks the last one written**.
`iter()` visits them all, starting with module exports in import order, then the
provider's own values. `init!()` builds an injectable provider and its modules from
scratch.

## Control how values are shared

| What you need | What to write |
| --- | --- |
| A fresh `T` on each request | `#[injectable]` on `T` |
| A shared `&T` | `#[provide]` on a provider field or `#[export]` on a module field |
| A shared `&T` built on first use | `#[lazy]` on a `Lazy<T>` field, or `LazyLock<T>` to share across threads |
| A fresh value for each scope | `#[scope(T)]` on the provider |
| A value passed in when creating a scope | `#[scope(#[arg] T)]` on the provider |
| A custom constructor | `#[inject(...)]` on a type or field, or `#[provide(T, ...)]` on a provider |
| Every value of a type | `All<T>` as a factory input, or `iter::<T>()` |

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

The client belongs to `App`, so both scopes borrow it. `Lazy<T>` is single-threaded;
use `LazyLock<T>` for a provider shared between threads.

## Handle messages

With the `messaging` feature, mark a function `#[handler]` to make it handle the
message it takes first. A provider creates the function's other arguments, then calls
it: `send(message)` returns the future of an `async fn`, and `send_now(message)` what any
other function returns. See [messaging][messaging].

## Further reading

- [Guide][guide] · Factories, trait objects, modules, `All<T>`, scopes, lazy values, and troubleshooting
- [Messaging][messaging] · Send messages to functions, with the `messaging` feature
- [Axum][axum] and [Actix Web][actix] · Inject services into request handlers
- [Leptos][leptos] · Share a provider across components
- [Publish/subscribe][pubsub] · Dispatch a message to multiple subscribers
- [Benchmarks][bench] · Compare generated code with handwritten Rust

[MIT license][license]

[guide]: https://github.com/nicolascotton/nject/blob/v0.7.0/nject/docs/guide.md
[messaging]: https://github.com/nicolascotton/nject/blob/v0.7.0/nject/docs/messaging.md
[axum]: https://github.com/nicolascotton/nject/tree/v0.7.0/examples/axum
[actix]: https://github.com/nicolascotton/nject/tree/v0.7.0/examples/actix
[leptos]: https://github.com/nicolascotton/nject/tree/v0.7.0/examples/leptos
[pubsub]: https://github.com/nicolascotton/nject/tree/v0.7.0/examples/pubsub
[bench]: https://github.com/nicolascotton/nject/tree/v0.7.0/examples/benchmark
[license]: https://github.com/nicolascotton/nject/blob/v0.7.0/LICENSE
