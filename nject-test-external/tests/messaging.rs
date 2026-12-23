//! A provider sending a message to the handler of another crate, a private function.

use nject::provider;
use nject_test_external::messaging::{Log, Rename};

#[provider]
struct App(#[provide] Log);

#[test]
fn sending_should_call_the_handler_of_another_crate() {
    let app = App(Log::default());

    assert_eq!(app.send_now(Rename("ada")), 1);
    assert_eq!(*app.0.0.borrow(), ["rename ada"]);
}
