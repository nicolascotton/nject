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
    // `crate::` resolves to this crate, even when imported from another one.
    #[export(&'prov dyn crate::Greeter, &self.greeter)]
    #[export(std::vec::Vec<T>, std::vec::Vec::new())]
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
    pub struct Module;
}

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
}
