#![warn(missing_docs)]
#![allow(clippy::needless_doctest_main)]
#![doc = include_str!("../README.md")]
mod core;
mod factory;
#[cfg(feature = "messaging")]
mod handler;
mod init;
mod inject;
mod injectable;
mod lazy;
mod module;
mod nested;
mod partial;
mod provider;
mod source;
mod subscribe;
use crate::core::{DeriveInput, ensure_unreserved_lifetimes, item_with_error, with_lint_attrs};
use init::handle_init;
use inject::handle_inject;
use injectable::handle_injectable;
use module::handle_module;
use proc_macro::TokenStream;
use provider::handle_provider;
use quote::{format_ident, quote};

// Attribute macros see unconfigured fields. Derives run after rustc evaluates cfg/cfg_attr,
// so disabled types are never named and tuple members have their actual indices.
fn derive_impl(
    item: TokenStream,
    bundle: Option<&str>,
    generate: fn(&DeriveInput) -> syn::Result<proc_macro2::TokenStream>,
    fallback: fn(&DeriveInput) -> proc_macro2::TokenStream,
) -> TokenStream {
    let result = syn::parse::<DeriveInput>(item).and_then(|mut input| {
        if let Some(bundle) = bundle {
            input.unpack_attrs(bundle)?;
        }
        // Nothing can be generated with a conflicting lifetime, not even the fallback.
        ensure_unreserved_lifetimes(&input.generics)?;
        Ok(generate(&input).unwrap_or_else(|e| {
            let extra = with_lint_attrs(&input, fallback(&input));
            let error = e.to_compile_error();
            quote! { #extra #error }
        }))
    });
    result.unwrap_or_else(|e| e.to_compile_error()).into()
}

fn reject_args(attr: TokenStream, name: &str, hint: Option<&str>) -> proc_macro2::TokenStream {
    if attr.is_empty() {
        return quote! {};
    }
    let tokens: proc_macro2::TokenStream = attr.into();
    let message = match hint {
        Some(hint) => format!("`#[{name}]` does not take arguments; {hint}"),
        None => format!("`#[{name}]` does not take arguments"),
    };
    syn::Error::new_spanned(tokens, message).to_compile_error()
}

fn prepare_derive(
    attr: TokenStream,
    item: TokenStream,
    name: &str,
    derive: proc_macro2::TokenStream,
    bundle: &str,
    names: &[&str],
) -> TokenStream {
    let attr_error = reject_args(attr, name, None);
    match syn::parse::<DeriveInput>(item) {
        Ok(mut input) => {
            let feature_error = subscribe::without_messaging(&mut input);
            input.pack_attrs(&format_ident!("{bundle}"), names, derive);
            quote! { #input #attr_error #feature_error }.into()
        }
        Err(e) => {
            let error = e.to_compile_error();
            quote! { #attr_error #error }.into()
        }
    }
}

/// For internal purposes only. Should not be used.
#[doc(hidden)]
#[proc_macro_derive(InjectableHelperAttr, attributes(inject))]
pub fn injectable_helper_attr(item: TokenStream) -> TokenStream {
    derive_impl(item, None, handle_injectable, |_| quote! {})
}

/// For internal purposes only. Should not be used.
#[doc(hidden)]
#[proc_macro_derive(ModuleHelperAttr, attributes(import, export, lazy, __nject_exports))]
pub fn module_helper_attr(item: TokenStream) -> TokenStream {
    derive_impl(
        item,
        Some("__nject_exports"),
        handle_module,
        module::gen_fallback_impls,
    )
}

/// For internal purposes only. Should not be used.
#[doc(hidden)]
#[proc_macro_derive(
    ProviderHelperAttr,
    attributes(import, provide, lazy, scope, __nject_sources)
)]
pub fn provider_helper_attr(item: TokenStream) -> TokenStream {
    derive_impl(
        item,
        Some("__nject_sources"),
        handle_provider,
        provider::gen_provider_core,
    )
}

/// For internal purposes only. Should not be used.
#[doc(hidden)]
#[proc_macro_derive(ScopeHelperAttr, attributes(arg, lazy))]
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
pub fn injectable(attr: TokenStream, item: TokenStream) -> TokenStream {
    let item: proc_macro2::TokenStream = item.into();
    let error = reject_args(
        attr,
        "injectable",
        Some("to inject a custom value or factory, use `#[inject(...)]`"),
    );
    quote! { #[derive(::nject::__private::InjectableHelperAttr)] #item #error }.into()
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
pub fn provider(attr: TokenStream, item: TokenStream) -> TokenStream {
    prepare_derive(
        attr,
        item,
        "provider",
        quote! { #[derive(::nject::__private::ProviderHelperAttr)] },
        "__nject_sources",
        subscribe::bundled(&["provide", "scope", "lazy"]),
    )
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
///     // Struct exports create their values.
///     // Types are resolved where the module is defined.
///     #[export(Rc<i32>, self.public.clone())]
///     pub struct Module {
///         #[export] // Field exports share the fields.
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
    prepare_derive(
        attr,
        item,
        "module",
        quote! { #[derive(::nject::__private::ModuleHelperAttr)] #[allow(clippy::duplicated_attributes)] },
        "__nject_exports",
        subscribe::bundled(&["export", "lazy"]),
    )
}

/// Make a function the handler of the message it takes first: a provider's `send` method calls it
/// with the message, and creates its other arguments, its dependencies, like the inputs of a
/// factory. It returns what the function returns.
/// ```rust
/// use nject::{handler, injectable, provider};
///
/// struct Ledger(i64);
///
/// struct Deposit(i64);
///
/// #[handler]
/// fn deposit(message: Deposit, ledger: &Ledger) -> i64 {
///     ledger.0 + message.0
/// }
///
/// struct Balance;
///
/// // Asynchronous handlers work the same way: `send` returns their future.
/// #[handler]
/// async fn balance(_: Balance, ledger: &Ledger) -> i64 {
///     ledger.0
/// }
///
/// #[provider]
/// struct App(#[provide] Ledger);
///
/// let app = App(Ledger(100));
/// assert_eq!(app.send(Deposit(20)), 120);
/// let future = app.send(Balance);
/// # let _ = future;
/// ```
///
/// Available with the `messaging` feature of `nject`.
///
/// `#[inject(..)]` on an argument gives that dependency, as on the field of an `#[injectable]`
/// struct: a value, or a closure whose typed arguments are dependencies.
///
/// The function stays as written, and can be private: `send` is the only other way to call it.
/// The message is the type of its first argument, a type of the crate defining the handler. A
/// message has one handler: a second function taking the same type doesn't compile. A handler can't
/// take `self`.
///
/// A message can borrow, and its handler return what borrows it. A handler can be generic over the
/// types and the constants of its message, which its dependencies can use:
/// ```rust
/// use nject::{handler, provider};
///
/// struct Repository<T>(Vec<T>);
///
/// struct Contains<'a, T>(&'a T);
///
/// #[handler]
/// fn contains<T: PartialEq>(message: Contains<'_, T>, repository: &Repository<T>) -> bool {
///     repository.0.contains(message.0)
/// }
///
/// #[provider]
/// struct App(#[provide] Repository<String>, #[provide] Repository<u8>);
///
/// let app = App(Repository(vec!["Ada".to_owned()]), Repository(vec![1, 2]));
/// assert!(app.send(Contains(&"Ada".to_owned())));
/// assert!(!app.send(Contains(&3)));
/// ```
///
/// The attribute adds a struct named like the function, holding its dependencies: it is hidden,
/// and errors about creating a dependency point to it.
#[cfg(feature = "messaging")]
#[proc_macro_attribute]
pub fn handler(attr: TokenStream, item: TokenStream) -> TokenStream {
    function_attribute(attr, item, handler::Kind::Handler)
}

/// Make a function a subscriber of the event it takes first, by reference: a provider's `publish`
/// method calls it, along with the other subscribers of the event, and creates its other
/// arguments, its dependencies, like the inputs of a factory. Available with the `messaging`
/// feature of `nject`.
///
/// Register subscribers on a module or a provider with `#[subscribe(..)]`: a subscriber that none
/// lists never runs. Publishing runs the subscribers of the provider's imports, in import order,
/// then its own. A module gives the subscribers of the modules it imports only when it forwards
/// them (`#[export] #[import]`). They run once, at the first place the imports give them, even when
/// several imports forward the module.
/// ```rust
/// use nject::{module, provider, subscriber};
/// use std::cell::RefCell;
///
/// struct Log(RefCell<Vec<String>>);
///
/// struct Signup(&'static str);
///
/// #[subscriber]
/// fn welcome(event: &Signup, log: &Log) {
///     log.0.borrow_mut().push(format!("welcome {}", event.0));
/// }
///
/// #[subscriber]
/// fn audit(event: &Signup, log: &Log) {
///     log.0.borrow_mut().push(format!("audit {}", event.0));
/// }
///
/// #[module]
/// #[subscribe(welcome, audit)]
/// struct Accounts;
///
/// #[provider]
/// struct App(#[import] Accounts, #[provide] Log);
///
/// let app = App(Accounts, Log(RefCell::new(Vec::new())));
/// // Every subscriber is sync: `now()` runs them without an executor.
/// app.publish(&Signup("ada")).now();
/// assert_eq!(*app.1.0.borrow(), ["welcome ada", "audit ada"]);
/// ```
///
/// A subscriber can be an `async fn`: `publish` returns a future, which runs each subscriber in
/// turn when awaited, creating its dependencies when its turn comes. Like a handler's, they can be
/// given by `#[inject(..)]` on their arguments. `now()` runs them only when
/// they are all sync.
///
/// A subscriber returns `()`, or `Result<(), E>` if it can fail: publishing then gives the first
/// error, and the next subscribers don't run. The subscribers of an event that can fail return the
/// same error type. The function stays as written, and can be private. The event can borrow: write
/// its lifetimes (ex: `event: &Renamed<'_>`). A subscriber can't be generic over types, nor take
/// `self`.
#[cfg(feature = "messaging")]
#[proc_macro_attribute]
pub fn subscriber(attr: TokenStream, item: TokenStream) -> TokenStream {
    function_attribute(attr, item, handler::Kind::Subscriber)
}

/// `#[handler]` or `#[subscriber]`, on `item`.
#[cfg(feature = "messaging")]
fn function_attribute(attr: TokenStream, item: TokenStream, kind: handler::Kind) -> TokenStream {
    let name = match kind {
        handler::Kind::Handler => "handler",
        handler::Kind::Subscriber => "subscriber",
    };
    let attr_error = reject_args(attr, name, None);
    let function = match syn::parse::<syn::ItemFn>(item.clone()) {
        Ok(function) => function,
        Err(_) => {
            let item: proc_macro2::TokenStream = item.into();
            let message = match kind {
                handler::Kind::Handler => {
                    "`#[handler]` goes on a function, taking the message it handles first"
                }
                handler::Kind::Subscriber => {
                    "`#[subscriber]` goes on a function, taking the event it subscribes to first"
                }
            };
            let error = syn::Error::new(proc_macro2::Span::call_site(), message).to_compile_error();
            return quote! { #item #attr_error #error }.into();
        }
    };
    let generated = handler::expand(&function, kind).unwrap_or_else(|e| {
        let error = e.to_compile_error();
        let function = handler::without_injects(&function);
        quote! { #function #error }
    });
    quote! { #generated #attr_error }.into()
}

/// Create a provider (or any injectable value), with the modules it imports.
///
/// # Expression form
///
/// `init!()` creates the provider from scratch: the modules it imports are created like any
/// `#[injectable]` type. Later fields can use the eager exports of earlier imports. Once the
/// provider exists, an export can depend on any of its imports (ex: `|port: u16| ...` below).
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
/// A module imported after another is created from its exports. When creating a module requires
/// the exports of a module that the provider doesn't import before it (ex: a field injected from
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
/// Repeated list entries are separate instances. If all listed constructors take no inputs,
/// `init!` can move matching modules into a result made of automatically injected owned
/// imports and optional `#[lazy]` fields. This requires a full match and no overriding
/// sources. Otherwise, normal injection resolves inputs at the destination, including its
/// local overrides. Unused bindings drop in reverse list order.
///
/// # Block form
///
/// The expression form can use borrowing modules to compute an owned result. When the result
/// retains a reference to a listed module, use the block form to keep the bindings in the
/// enclosing scope. List the module with an elided or named lifetime (ex: `PortModule<'_>`
/// or `PortModule<'a>`).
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
///     let provider: Provider = ConfigModule, PortModule<'_>;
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
///
/// # Limitations
///
/// `init!` is meant to be called with specified types. In a generic function, the listed modules,
/// and the value created from them, can't use its generic parameters (ex: `init!(M<T>)`): `init!`
/// chooses between the exports of the modules by comparing types, which must be known. Otherwise,
/// compilation fails with "type annotations needed". Without a list, `init!()` doesn't choose
/// between exports: the value it creates, and the modules it imports, can use generic parameters.
#[proc_macro]
pub fn init(item: TokenStream) -> TokenStream {
    handle_init(item).unwrap_or_else(|e| e.to_compile_error().into())
}
