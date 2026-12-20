//! A provider publishing events to the subscribers of another crate, and sending messages to its
//! handlers: private functions, which its public modules list.
#![cfg(feature = "messaging")]

use nject::provider;
use nject_test_external::messaging::{Accounts, Log, Rename, Signup, Users};
use std::pin::pin;
use std::task::{Context, Poll, Waker};

/// Runs a future to completion: those of these tests never wait.
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
    }
}

/// Imports `Accounts`, and `Users`, which forwards it.
#[provider]
struct App(#[import] Accounts, #[import] Users, #[provide] Log);

fn app() -> App {
    App(Accounts, Users(Accounts), Log::default())
}

#[test]
fn publishing_should_run_the_subscribers_of_another_crate_once() {
    let app = app();

    assert_eq!(block_on(app.publish(&Signup("ada"))), Ok(()));
    assert_eq!(*app.2.0.borrow(), ["welcome ada", "audit ada"]);
}

#[test]
fn sending_should_call_the_handler_of_another_crate() {
    let app = app();

    assert_eq!(app.send(Rename("ada")), 1);
    assert_eq!(*app.2.0.borrow(), ["rename ada"]);
}
