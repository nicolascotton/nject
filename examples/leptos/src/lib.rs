mod counter;
pub use counter::*;
use nject::{init, injectable, provider};
use std::cell::OnceCell;

thread_local! {
    /// The provider shared by the application, leaked to live for the whole program.
    static PROVIDER: OnceCell<&'static Provider> = const { OnceCell::new() };
}

#[injectable]
#[provider]
pub struct Provider {
    #[import]
    counter_mod: CounterModule,
}

impl Provider {
    /// Initialize the shared provider. Must be called once, before any injection.
    pub fn init() {
        let provider: &'static Provider = Box::leak(Box::new(init!()));
        PROVIDER.with(|cell| {
            if cell.set(provider).is_err() {
                panic!("Provider already initialized");
            }
        });
    }

    /// Injects types providable by the shared provider.
    /// The provider must be initialized before calling inject.
    pub fn inject<T>() -> T
    where
        Provider: nject::Provider<'static, T>,
    {
        let provider = PROVIDER.with(|cell| *cell.get().expect("Provider not initialized"));
        provider.provide()
    }
}
