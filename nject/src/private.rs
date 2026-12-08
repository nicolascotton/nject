//! The items that the generated code names, or that compile errors show (ex: `Bool`, `Exported`).
//! They are not part of the public API: they can change in any release.

use crate::Provider;
pub use crate::init_context::WithModules;
pub use crate::partial::{
    AsWritten, Before, Creating, FieldAt, Fields, InScope, Index, IterateBefore, Precedes,
    SelectBefore, SelectFields, Values, value_id,
};
pub use crate::short::{
    ImportAtShort, IterateModuleShort, LongLeaf, ModuleKeyShort, ModuleProvideShort,
    ProvideAtBorrow, ProvideShortIf, RefInjectableBorrow, RefShort, RefShortIf, ShortLeaf,
    ShortModuleLeaf,
};
pub use crate::type_selection::{
    At, Bool, DistinctImports, Empty, ExportTree, Exported, ForBorrow, ForField, HasExport,
    ImportAt, ImportedOnce, ImportsDisjoint, IterateAll, IterateCount, IterateExports,
    IterateModule, IterateSome, IterateSources, IterateTree, Iterates, Leaf, LeafIs, ModuleExports,
    ModuleKey, ModuleLeaf, ModuleProvide, Node, OfBorrow, ProvideAt, ProvideOr, ProvideTo, Select,
    SelectOr, SourceOr, provide_field,
};
#[cfg(feature = "macro")]
pub use nject_macro::{
    InjectableHelperAttr, ModuleHelperAttr, ProviderHelperAttr, ScopeHelperAttr,
};

/// Provides a factory input, for the bounds of generated factories. `F` is the type of the input
/// as a function of the provider borrow (see `OfBorrow`): `for<'b> fn(&'b ()) -> Wrapper` gives
/// `Wrapper<'prov>` (Rust elides even a hidden path lifetime to the borrow), and is valid in bounds
/// without the generic params it uses outliving `'prov`.
#[doc(hidden)]
// Reported when rustc doesn't report the missing type itself (ex: in the bounds of a field after the
// sources of a struct, for every borrow of its temporary provider).
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot provide a factory input: `{F}`",
    label = "a factory input is not provided by `{Self}`",
    note = "the input is the type returned by `{F}`, for the provider borrow",
    note = "`{Self}` can provide types marked `#[injectable]`, types given by its `#[provide]` attributes, and types exported (`#[export]`) by the modules it imports",
    note = "a `__NjectPartial…` provider creates a field after the sources of a struct: it gives the sources of the fields before it, then what the provider creating the struct gives"
)]
pub trait ProvideInput<'prov, F: OfBorrow<&'prov ()>> {
    fn provide_input(&'prov self) -> F::Value;
}

impl<'prov, P: Provider<'prov, F::Value>, F: OfBorrow<&'prov ()>> ProvideInput<'prov, F> for P {
    #[inline(always)]
    fn provide_input(&'prov self) -> F::Value {
        self.provide()
    }
}

/// Calls the factory of an injectable with one of its inputs, for an input using the generic params
/// of the injectable. The factory is higher-ranked over the provider borrow: there, the input's type
/// (ex: `&'b Wrapper<T>`) needs no bound for them to outlive `'prov`, so the injectable can be bound
/// for every provider borrow (`for<'p>`, ex: in generic code) without being `'static`. Unlike a
/// provider's or a module's factory, an injectable's has no `&'prov self` implying it.
#[doc(hidden)]
#[inline(always)]
pub fn with_input<'prov, P: ProvideInput<'prov, F>, F: for<'b> OfBorrow<&'b ()>, R>(
    provider: &'prov P,
    factory: impl for<'b> FnOnce(<F as OfBorrow<&'b ()>>::Value) -> R,
) -> R {
    factory(provider.provide_input())
}

/// Creates the value of the `Key`-th export of a module (`At<N>` from 1), in the order they are
/// written: on its struct, then on its fields.
///
/// `Key` tells the exports apart: types alone could overlap for some generic args (ex: `T` and
/// `u8` exported by a `Module<T>`).
#[doc(hidden)]
pub trait RefInjectable<'prov, Key, Value, Provider> {
    fn inject(&'prov self, provider: &'prov Provider) -> Value;
}

/// Creates the value of `init!` from its last intermediate provider. Its message explains
/// how to list modules when one of them is created from the exports of another.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`init!` cannot create `{Value}`",
    label = "cannot create `{Value}` from the modules listed here",
    note = "`init!` creates the listed modules in order, each from the exports of the modules listed before it, then creates `{Value}`",
    note = "if a module is created from the exports of another module, list both modules, dependencies first: `init!(FirstModule, SecondModule)`",
    note = "if a module keeps references to the exports of another module, use the block form: `init! {{ let provider: Provider = FirstModule, SecondModule<'_>; }}`"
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

/// The module of an imported field: the field's type, or the type it references (ex: through an
/// alias like `type Shared<'a> = &'a Module`). `P` makes this projection local to the provider's
/// crate for coherence, even when the module is external.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an nject module",
    note = "mark the imported module struct with `#[module]`"
)]
pub trait AsModule<P = ()> {
    type Module;
    fn as_module(&self) -> &Self::Module;
}

impl<P, M: AsModule<P>> AsModule<P> for &M {
    type Module = M::Module;
    #[inline]
    fn as_module(&self) -> &Self::Module {
        M::as_module(self)
    }
}

impl<P, M: AsModule<P>> AsModule<P> for &mut M {
    type Module = M::Module;
    #[inline]
    fn as_module(&self) -> &Self::Module {
        M::as_module(self)
    }
}
