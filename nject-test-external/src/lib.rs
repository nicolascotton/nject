//! Modules defined in an external crate and re-exported through various paths,
//! used by `nject`'s integration tests.

mod greeting {
    use nject::{injectable, module};

    pub trait Greeter {
        fn greet(&self) -> &str;
    }

    #[injectable]
    struct HiddenGreeter;

    impl Greeter for HiddenGreeter {
        fn greet(&self) -> &str {
            "external"
        }
    }

    #[injectable]
    #[module]
    // Relative paths, resolved here even when imported from another crate.
    #[export(&'prov dyn Greeter, &self.greeter)]
    #[export(Vec<T>, Vec::new())]
    pub struct Module<T> {
        greeter: HiddenGreeter,
        #[inject(core::marker::PhantomData)]
        marker: core::marker::PhantomData<T>,
    }
}

mod config {
    use nject::{injectable, module};

    #[injectable]
    #[module]
    #[export(u16, 2)]
    // `crate::Token` is a private import: it is only valid in this crate.
    #[export(crate::Token, crate::Token(3))]
    pub struct Module;
}

mod token {
    #[derive(Debug, PartialEq)]
    pub struct Token(pub u8);
}

use token::Token;

mod internal {
    use nject::{injectable, module};

    #[derive(Debug, PartialEq)]
    #[injectable]
    pub struct InternalDep(#[inject(42)] pub(crate) i32);

    impl InternalDep {
        pub fn value(&self) -> i32 {
            self.0
        }
    }

    #[injectable]
    #[module]
    pub struct InternalModule<T> {
        #[export]
        dep: InternalDep,
        #[inject(core::marker::PhantomData)]
        marker: core::marker::PhantomData<T>,
    }
}

/// Re-exported under the same name as its definition.
pub use greeting::{Greeter, Module};
pub use internal::InternalDep;

/// Re-exported under a different name, from a nested module.
pub mod api {
    pub use crate::config::Module as ConfigModule;
    pub use crate::internal::InternalModule;
    pub use crate::token::Token;
}

/// A private handler of a public message, for providers of other crates (see `tests/messaging.rs`).
pub mod messaging {
    use nject::handler;
    use std::cell::RefCell;

    /// What the handler did, in order.
    #[derive(Default)]
    pub struct Log(pub RefCell<Vec<String>>);

    pub struct Rename(pub &'static str);

    #[handler]
    fn rename(message: Rename, log: &Log) -> usize {
        log.0.borrow_mut().push(format!("rename {}", message.0));
        log.0.borrow().len()
    }
}
