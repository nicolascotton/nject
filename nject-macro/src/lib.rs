#![warn(missing_docs)]
#![allow(clippy::needless_doctest_main)]
#![doc = include_str!("../README.md")]
mod core;
mod init;
mod inject;
mod injectable;
mod module;
mod provider;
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
            input.pack_attrs(&format_ident!("{bundle}"), names);
            quote! { #derive #input #attr_error }.into()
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
#[proc_macro_derive(ModuleHelperAttr, attributes(export, __nject_exports))]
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
    attributes(import, provide, scope, __nject_sources)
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
        &["provide", "scope"],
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
        &["export"],
    )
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
/// provider. List the module with an elided or named lifetime (ex: `PortModule<'_>` or
/// `PortModule<'a>`).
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
/// # Generic code
///
/// Listed modules can use the type and const parameters of the enclosing function. When creating
/// a value from them depends on these parameters, bound the intermediate provider of `init!` for
/// the value: `nject::WithModules<&'p M<T>>` for one module, or
/// `nject::with_modules!('p, M1<T>, M2, ...)` for several modules.
///
/// ```rust
/// use nject::{Provider, init, injectable, module, with_modules};
///
/// #[injectable]
/// #[module]
/// #[export(T, T::default())]
/// #[export(u8, 42)]
/// struct M<T: Default>(#[inject(core::marker::PhantomData)] core::marker::PhantomData<T>);
///
/// fn value<T: Default>() -> T
/// where
///     for<'p> with_modules!('p, M<T>): Provider<'p, T>,
/// {
///     init!(M<T>)
/// }
///
/// assert_eq!(value::<u8>(), 42); // The last export wins when T is u8.
/// assert_eq!(value::<u16>(), 0);
/// ```
///
/// A bound for every provider borrow (`for<'p>` above) can require the type arguments of the
/// modules to be `'static` on current Rust. Borrowing a local module in a concrete `init!` block
/// doesn't require it to be `'static`.
#[proc_macro]
pub fn init(item: TokenStream) -> TokenStream {
    handle_init(item).unwrap_or_else(|e| e.to_compile_error().into())
}
