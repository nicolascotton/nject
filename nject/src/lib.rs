#![no_std]
#![warn(missing_docs)]
#![allow(clippy::needless_doctest_main)]
#![doc = include_str!("../README.md")]

#[cfg(feature = "macro")]
pub use nject_macro::{init, inject, injectable, module, provider};

#[cfg(feature = "macro")]
#[doc(hidden)]
pub use nject_macro::{
    __nject_finalize_imports, InjectableHelperAttr, ModuleHelperAttr, ProviderHelperAttr,
    ScopeHelperAttr,
};

/// Provide a value for a specified type. Implemented by `#[provider]`, for the types it can provide
/// (ex: the values given by its `#[provide]` attributes).
/// ```rust
/// use nject::{injectable, provider};
///
/// struct DependencyToProvide {
///     value: i32,
/// }
///
/// struct SharedDependencyToProvide {
///     value: i32,
/// }
///
/// #[injectable]
/// struct Facade<'a>(DependencyToProvide, &'a SharedDependencyToProvide);
///
/// #[provider]
/// #[provide(DependencyToProvide, DependencyToProvide { value: 42 })]
/// struct Provider {
///     #[provide]
///     shared: SharedDependencyToProvide
/// }
///
/// let provider = Provider { shared: SharedDependencyToProvide { value: 123 } };
/// let facade: Facade = provider.provide();
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot provide `{Value}`",
    label = "`{Value}` is not provided by `{Self}`",
    note = "`{Self}` can provide types marked `#[injectable]`, types given by its `#[provide]` attributes, and types exported (`#[export]`) by the modules it imports"
)]
pub trait Provider<'prov, Value> {
    /// Provides a value of type `Value`.
    fn provide(&'prov self) -> Value;
}

/// Inject dependencies for a specific type and return its value. Should be used with the `injectable` macro for a better experience.
/// ```rust
/// use nject::{injectable, provider};
///
/// struct Dependency {
///     value: i32,
/// }
///
/// #[injectable]
/// struct Facade {
///     #[inject(Dependency { value: 42 })]
///     dep: Dependency
/// }
///
/// #[provider]
/// struct Provider;
///
/// let _facade: Facade = Provider.provide();
/// ```
/// It can also be implemented manually:
/// ```rust
/// use nject::{Injectable, Provider, provider};
///
/// struct Greeting(String);
///
/// impl<'prov, P> Injectable<'prov, P> for Greeting
/// where
///     P: Provider<'prov, &'prov str>,
/// {
///     fn inject(provider: &'prov P) -> Self {
///         Greeting(format!("Hello {}", provider.provide()))
///     }
/// }
///
/// #[provider]
/// #[provide(&'prov str, "world")]
/// struct Prov;
///
/// let greeting: Greeting = Prov.provide();
/// assert_eq!(greeting.0, "Hello world");
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be provided by `{Provider}`",
    label = "`{Self}` is not provided by `{Provider}`",
    note = "`{Provider}` can provide types marked `#[injectable]`, types given by its `#[provide]` attributes, and types exported (`#[export]`) by the modules it imports"
)]
pub trait Injectable<'prov, Provider> {
    /// Creates the value, injecting its dependencies from `provider`.
    fn inject(provider: &'prov Provider) -> Self;
}

/// Import exportations made from a module. Implemented by `#[provider]` for its fields marked
/// `#[import]`.
/// ```rust
/// use nject::{init, injectable, provider};
///
/// mod sub {
///     use nject::{injectable, module};
///
///     #[injectable]
///     struct InternalType(#[inject(123)] i32); // Not visible outside of module.
///
///     #[injectable]
///     pub struct Facade<'a> {
///         hidden: &'a InternalType
///     }
///
///     #[injectable]
///     #[module]
///     pub struct SubModule {
///         #[export]
///         hidden: InternalType
///     }
/// }
///
/// #[injectable]
/// #[provider]
/// struct Provider(#[import] sub::SubModule);
///
/// fn main() {
///     let provider: Provider = init!();
///     let facade = provider.provide::<sub::Facade>();
/// }
/// ```
pub trait Import<Module> {
    /// The imported module.
    fn reference(&self) -> &Module;
}

/// For internal purposes only. Should not be used.
#[doc(hidden)]
pub trait RefInjectable<'prov, Value, Provider> {
    fn inject(&'prov self, provider: &'prov Provider) -> Value;
}

impl<'prov, 'module, Value, Provider, Module> RefInjectable<'prov, Value, Provider>
    for &'module Module
where
    'module: 'prov,
    Module: RefInjectable<'prov, Value, Provider>,
{
    #[inline]
    fn inject(&'prov self, provider: &'prov Provider) -> Value {
        (**self).inject(provider)
    }
}

/// For internal purposes only. Should not be used.
#[doc(hidden)]
pub trait RefIterable<'prov, Value, Provider> {
    fn inject(&'prov self, provider: &'prov Provider, index: usize) -> Value;
}

impl<'prov, 'module, Value, Provider, Module> RefIterable<'prov, Value, Provider>
    for &'module Module
where
    'module: 'prov,
    Module: RefIterable<'prov, Value, Provider>,
{
    #[inline]
    fn inject(&'prov self, provider: &'prov Provider, index: usize) -> Value {
        (**self).inject(provider, index)
    }
}

/// Iterate over all the values of a type exported by the modules imported by a provider
/// (`#[export(...)]` on the module struct), in import order.
/// Providers expose it through their `iter` method; use the trait to write code generic over providers.
/// ```rust
/// use nject::{Iterable, init, injectable, module, provider};
///
/// #[injectable]
/// #[module]
/// #[export(u8, 1)]
/// struct One;
///
/// #[injectable]
/// #[module]
/// #[export(u8, 2)]
/// struct Two;
///
/// #[injectable]
/// #[provider]
/// struct Provider(#[import] One, #[import] Two);
///
/// fn sum<'prov>(provider: &'prov impl Iterable<'prov, u8>) -> u8 {
///     provider.iter().sum()
/// }
///
/// let provider: Provider = init!();
/// assert_eq!(provider.iter::<u8>().collect::<Vec<_>>(), vec![1, 2]);
/// assert_eq!(sum(&provider), 3);
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot iterate over `{T}`",
    label = "no module imported by `{Self}` exports `{T}`",
    note = "iteration covers the types exported with `#[export(...)]` on the struct of the modules imported by `{Self}`"
)]
pub trait Iterable<'prov, T> {
    /// Iterates over the exported values of type `T`, in import order.
    fn iter(&'prov self) -> impl Iterator<Item = T>;
}

/// For internal purposes only. Should not be used.
/// The `N`-th type exported on a module struct. The type is written in the module's scope,
/// so providers can name it through the module type, whatever the path used to import it.
///
/// `Provider` is the importing provider. It does not change the exported type, but makes the
/// trait reference local to the provider's crate: without a local type, coherence cannot rely
/// on impls from other crates and would consider the exports of imported modules as
/// overlapping with the provider's blanket impl.
#[doc(hidden)]
pub trait Export<'prov, const N: usize, Provider> {
    type Ty;
}

/// For internal purposes only. Should not be used.
/// Implemented only when `Self` and `Other` are the same type. Exports are merged by type name
/// (paths are ignored), so exports with the same name must be the same type.
/// ```compile_fail,E0277
/// use nject::{init, injectable, provider};
///
/// mod one {
///     use nject::{injectable, module};
///     pub trait Greeter {}
///     #[injectable]
///     struct One;
///     impl Greeter for One {}
///     #[injectable]
///     #[module]
///     #[export(&'prov dyn Greeter, &self.0)]
///     pub struct OneModule(One);
/// }
///
/// mod two {
///     use nject::{injectable, module};
///     pub trait Greeter {} // A different trait, with the same name.
///     #[injectable]
///     struct Two;
///     impl Greeter for Two {}
///     #[injectable]
///     #[module]
///     #[export(&'prov dyn Greeter, &self.0)]
///     pub struct TwoModule(Two);
/// }
///
/// #[injectable]
/// #[provider]
/// struct Provider(#[import] one::OneModule, #[import] two::TwoModule);
///
/// let provider: Provider = init!();
/// let _ = provider.iter::<&dyn one::Greeter>().count();
/// ```
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` and `{Other}` are different types exported with the same name",
    label = "exports `{Self}`, a different type than `{Other}` with the same name",
    note = "exports are merged by type name, ignoring paths (`crate::model::User` and `User` are merged), so exports with the same name must be the same type",
    note = "give one of the types a distinct name with a type alias (ex: `pub type HttpConfig = http::Config;`) and export it with that name"
)]
pub trait SameExport<Other> {
    fn into_same(self) -> Other;
}

impl<T> SameExport<T> for T {
    #[inline(always)]
    fn into_same(self) -> T {
        self
    }
}

/// For internal purposes only. Should not be used.
/// Creates the value of `init!` from its last intermediate provider. Its message explains
/// how to list modules when one of them is created from the exports of another.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`init!` cannot create `{Value}`",
    label = "cannot create `{Value}` from the modules listed here",
    note = "`init!` creates the listed modules in order, each from the exports of the modules listed before it, then creates `{Value}`",
    note = "if a module is created from the exports of another module, list both modules, dependencies first: `init!(FirstModule, SecondModule)`",
    note = "if a module keeps references to the exports of another module, use the block form: `init! {{ let provider: Provider = FirstModule, SecondModule<'a>; }}`"
)]
pub trait InitProvider<'prov, Value> {
    fn init(&'prov self) -> Value;
}

impl<'prov, Value, P> InitProvider<'prov, Value> for P
where
    P: Provider<'prov, Value>,
{
    #[inline(always)]
    fn init(&'prov self) -> Value {
        self.provide()
    }
}

/// For internal purposes only. Should not be used.
/// Associates a module type (whatever its generic args) to a unique marker type.
#[doc(hidden)]
pub trait ModuleFamily {
    type Family;
}

/// For internal purposes only. Should not be used.
/// Like [`Import`], but keyed by the module family: a provider imports at most one module
/// of a given family, which lets the associated `Module` type determine the module's
/// generic args.
#[doc(hidden)]
pub trait ImportFamily<Family> {
    type Module;
    fn reference(&self) -> &Self::Module;
}

/// For internal purposes only. Should not be used.
/// Orchestrates chaining through module macros, accumulating exports.
#[doc(hidden)]
#[macro_export]
macro_rules! __nject_next {
    // Recursive case: more modules to process
    (
        next = [($next_macro:path, [$($next_field:tt)*], [$($next_ty:tt)*], [$($next_args:tt)*]) $(, ($($remaining:tt)*))*],
        exports = [$($exports:tt)*],
        $($provider_info:tt)*
    ) => {
        $next_macro! {
            @nject_collect
            next = [$(($($remaining)*)),*],
            field = [$($next_field)*],
            module_ty = [$($next_ty)*],
            module_args = [$($next_args)*],
            exports = [$($exports)*],
            $($provider_info)*
        }
    };
    // Base case: no more modules → call finalizer
    (
        next = [],
        exports = [$($exports:tt)*],
        $($provider_info:tt)*
    ) => {
        ::nject::__nject_finalize_imports! {
            exports = [$($exports)*],
            $($provider_info)*
        }
    };
}
