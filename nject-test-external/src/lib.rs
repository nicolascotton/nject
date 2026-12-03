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

/// A library with a public provider and module, backed by private types and private imports.
pub mod services {
    use nject::{injectable, module, provider};

    struct Field(u8);
    struct Made(u8);
    struct Internal(u8);
    #[module]
    #[export(&'prov Internal, &self.0)]
    pub struct LibraryModule(Internal);

    // Field exports which don't use the module parameter are resolved by family.
    #[module]
    struct PrivateModule<T>(#[export] Field, T);

    #[injectable]
    pub struct Facade<'a>(&'a Internal);
    impl Facade<'_> {
        pub fn value(&self) -> u8 {
            self.0.0
        }
    }

    #[provider]
    #[provide(Made, |field: &Field| Made(field.0))]
    #[provide(u8, |made: Made| made.0)]
    #[scope(#[arg] u16)]
    pub struct Services(
        #[import] PrivateModule<i16>,
        #[import] PrivateModule<i32>,
        #[provide] Internal,
    );

    pub fn provider() -> Services {
        Services(
            PrivateModule(Field(1), 0),
            PrivateModule(Field(2), 0),
            Internal(3),
        )
    }
    pub fn module() -> LibraryModule {
        LibraryModule(Internal(4))
    }
}
