#![warn(missing_docs)]
#![allow(clippy::needless_doctest_main)]
#![doc = include_str!("../README.md")]
mod core;
mod finalize;
mod init;
mod inject;
mod injectable;
mod module;
mod provider;
use crate::core::item_with_error;
use finalize::handle_finalize_imports;
use init::handle_init;
use inject::handle_inject;
use injectable::handle_injectable;
use module::handle_module;
use proc_macro::TokenStream;
use provider::handle_provider;
use quote::quote;

/// For internal purposes only. Should not be used.
#[doc(hidden)]
#[proc_macro_derive(InjectableHelperAttr, attributes(inject))]
pub fn injectable_helper_attr(_item: TokenStream) -> TokenStream {
    TokenStream::new()
}

/// For internal purposes only. Should not be used.
#[doc(hidden)]
#[proc_macro_derive(ModuleHelperAttr, attributes(export))]
pub fn module_helper_attr(_item: TokenStream) -> TokenStream {
    TokenStream::new()
}

/// For internal purposes only. Should not be used.
#[doc(hidden)]
#[proc_macro_derive(ProviderHelperAttr, attributes(import, provide, scope))]
pub fn provider_helper_attr(_item: TokenStream) -> TokenStream {
    TokenStream::new()
}

/// For internal purposes only. Should not be used.
#[doc(hidden)]
#[proc_macro_derive(ScopeHelperAttr, attributes(arg))]
pub fn scope_helper_attr(_item: TokenStream) -> TokenStream {
    TokenStream::new()
}

/// Mark a struct as injectable.
/// ```rust
/// use nject::{injectable, provider};
///
/// #[injectable]
/// struct Facade;
///
/// #[provider]
/// struct Provider;
///
/// let facade: Facade = Provider.provide();
/// ```
#[proc_macro_attribute]
pub fn injectable(_attr: TokenStream, item: TokenStream) -> TokenStream {
    handle_injectable(item.clone()).unwrap_or_else(|e| {
        item_with_error(item, e, quote!(::nject::InjectableHelperAttr), |_| quote!())
    })
}

/// Use the given value to inject.
/// ```rust
/// use nject::{inject, injectable, provider};
///
/// #[inject(Self { value: 42 })]
/// struct DepOne {
///     value: i32,
/// }
///
/// #[inject(|injectable_dep: DepOne| Self(12, injectable_dep))]
/// struct DepTwo(i32, DepOne);
///
/// #[injectable]
/// struct Facade(DepOne, DepTwo, #[inject(123)] i32);
///
/// #[provider]
/// struct Provider;
///
/// let facade: Facade = Provider.provide();
/// ```
#[proc_macro_attribute]
pub fn inject(attr: TokenStream, item: TokenStream) -> TokenStream {
    handle_inject(item.clone(), attr)
        .unwrap_or_else(|e| item_with_error(item, e, quote!(), |_| quote!()))
}

/// Provide a value for a specific type.
/// ```rust
/// use nject::{injectable, provider};
///
/// struct Dependency {
///     value: i32,
/// }
///
/// struct SharedDependency {
///     value: i32,
/// }
///
/// #[injectable]
/// struct Facade<'a>(Dependency, &'a SharedDependency);
///
/// #[provider]
/// #[provide(Dependency, Dependency { value: 123 })]
/// struct Provider {
///     #[provide]
///     shared: SharedDependency
/// }
///
/// let provider = Provider { shared: SharedDependency { value: 456 } };
/// let dependency: Dependency = provider.provide();
/// let facade: Facade = provider.provide();
/// ```
#[proc_macro_attribute]
pub fn provider(_attr: TokenStream, item: TokenStream) -> TokenStream {
    handle_provider(item.clone()).unwrap_or_else(|e| {
        item_with_error(
            item,
            e,
            quote!(::nject::ProviderHelperAttr),
            provider::gen_provider_core,
        )
    })
}

/// Declare a module to export internal types.
/// ```rust
/// use nject::{init, injectable, provider};
///
/// mod sub {
///     use nject::{injectable, module};
///     use std::rc::Rc;
///
///     #[injectable]
///     struct InternalType(#[inject(123)] i32); // Not visible outside of module.
///
///     #[injectable]
///     pub struct Facade<'a> {
///         hidden: &'a InternalType,
///         public: Rc<i32>,
///     }
///
///     #[injectable]
///     #[module]
///     // Public type exports must be made on the struct (not the fields).
///     // Types are resolved where the module is defined.
///     #[export(Rc<i32>, self.public.clone())]
///     pub struct Module {
///         #[export] // Fields exports are for internal types.
///         hidden: InternalType,
///         #[inject(Rc::new(456))]
///         public: Rc<i32>,
///     }
/// }
///
/// #[injectable]
/// #[provider]
/// struct Provider {
///     #[import]
///     sub_mod: sub::Module,
/// }
///
/// fn main() {
///     let provider: Provider = init!();
///     let facade = provider.provide::<sub::Facade>();
/// }
/// ```
#[proc_macro_attribute]
pub fn module(attr: TokenStream, item: TokenStream) -> TokenStream {
    handle_module(attr, item.clone()).unwrap_or_else(|e| {
        item_with_error(
            item,
            e,
            quote!(::nject::ModuleHelperAttr),
            module::gen_fallback_macro,
        )
    })
}

/// Create a provider (or any injectable value), with the modules it imports.
///
/// # Expression form
///
/// `init!()` creates the provider from scratch: the modules it imports are created like any
/// `#[injectable]` type. Module exports are only used once the provider exists, so an export can
/// depend on the exports of other modules (ex: `|port: u16| ...` below).
///
/// ```rust
/// use nject::{init, injectable, module, provider};
///
/// #[injectable]
/// #[module]
/// #[export(u16, 5432)]
/// struct ConfigModule;
///
/// #[injectable]
/// #[module]
/// #[export(String, |port: u16| format!("localhost:{port}"))]
/// struct UrlModule;
///
/// #[injectable]
/// #[provider]
/// struct Provider(#[import] ConfigModule, #[import] UrlModule);
///
/// let provider: Provider = init!();
/// assert_eq!(provider.provide::<String>(), "localhost:5432");
/// ```
///
/// When creating a module requires the exports of another module (ex: a field injected from
/// them), list the modules, dependencies first. `init!` creates them in order, each from the
/// exports of the modules listed before it, then creates the value from the exports of all of them.
///
/// ```rust
/// use nject::{init, injectable, module, provider};
///
/// #[injectable]
/// #[module]
/// #[export(u16, 5432)]
/// struct ConfigModule;
///
/// struct Pool {
///     port: u16,
/// }
///
/// #[injectable]
/// #[module]
/// struct PoolModule {
///     // Created from the export of `ConfigModule`.
///     #[inject(|port: u16| Pool { port })]
///     #[export]
///     pool: Pool,
/// }
///
/// #[injectable]
/// #[provider]
/// struct Provider(#[import] PoolModule);
///
/// let provider: Provider = init!(ConfigModule, PoolModule);
/// assert_eq!(provider.provide::<&Pool>().port, 5432);
/// ```
///
/// The listed modules are only used to create the modules after them and the value: the provider
/// creates its own instance of each module it imports.
///
/// # Block form
///
/// When a module keeps references to the exports of another module, the modules listed before it
/// must outlive the provider. The block form declares them in the enclosing scope, with the
/// provider. List the module with its lifetime argument, of any name (ex: `PortModule<'a>`).
///
/// ```rust
/// use nject::{init, injectable, module, provider};
///
/// #[injectable]
/// struct Config {
///     #[inject(5432)]
///     port: u16,
/// }
///
/// #[injectable]
/// #[module]
/// struct ConfigModule {
///     #[export]
///     config: Config,
/// }
///
/// #[injectable]
/// #[module]
/// #[export(u16, self.0.port)]
/// // Keeps a reference to the export of `ConfigModule`.
/// struct PortModule<'a>(&'a Config);
///
/// #[injectable]
/// #[provider]
/// struct Provider<'a>(#[import] PortModule<'a>);
///
/// init! {
///     let provider: Provider = ConfigModule, PortModule<'a>;
/// }
/// assert_eq!(provider.provide::<u16>(), 5432);
/// ```
///
/// A block can declare several values. Omit `=` and the module list to create a value from
/// scratch, like `init!()`.
///
/// ```rust
/// use nject::{init, injectable, provider};
///
/// #[injectable]
/// #[provider]
/// struct Provider;
///
/// #[injectable]
/// #[provider]
/// struct OtherProvider;
///
/// init! {
///     let provider: Provider;
///     let other: OtherProvider;
/// }
/// ```
#[proc_macro]
pub fn init(item: TokenStream) -> TokenStream {
    handle_init(item).unwrap_or_else(|e| e.to_compile_error().into())
}

/// For internal purposes only. Should not be used.
#[doc(hidden)]
#[proc_macro]
pub fn __nject_finalize_imports(item: TokenStream) -> TokenStream {
    handle_finalize_imports(item).unwrap_or_else(|e| e.to_compile_error().into())
}
