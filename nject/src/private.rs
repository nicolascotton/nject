//! The items that the generated code names, or that compile errors show (ex: `Bool`, `Exported`).
//! They are not part of the public API: they can change in any release.

use crate::Provider;
pub use crate::init_context::WithModules;
pub use crate::lazy::{LazyLeaf, OwnerOf, OwnerView};
pub use crate::lookup::{Record, Records, Table};
pub use crate::nested::{Local, ReExport};
pub use crate::partial::{
    Before, Fields, InScope, Index, Precedes, SelectBefore, SelectFieldsBounded, Values, value_id,
};
pub use crate::resolve::{
    Action, Bound, Dep, ExportBefore, ExportInput, ExportKey, FieldKeyFrom, FieldSources, Forward,
    InModule, InView, Inject, Input, KeyFrom, KeyOf, ListedBefore, Merge, NoBound, NoRequest,
    Nothing, Number, OuterKey, Own, Partial, Previous, ProvideListedBefore,
    ProvideListedBeforeBorrow, Request, Resolve, SelectBounded, Selection, Sources, ViewBound,
    Written, resolve, with_input, with_written,
};
pub use crate::short::{
    LongLeaf, ModuleKeyEager, ModuleKeyShort, ModuleProvideEager, ModuleProvideEagerShort,
    ModuleProvideShort, ProvideAtBorrow, RefInjectableBorrow, RefShort, ShortModuleLeaf,
};
pub use crate::traversal::Traversal;
pub use crate::type_selection::{
    At, Bool, Empty, ExportTree, Exported, HasExport, ImportAt, IterateExports, IterateModule,
    IterateSources, IterateTree, Last, LastBelow, Leaf, LeafIs, ModuleExports, ModuleKey,
    ModuleLeaf, ModuleProvide, Node, OfBorrow, ProvideAt, names_borrow,
};
pub use crate::view::{
    BelowOwn, ImportVia, IterateVia, IteratedBelow, ProvideVia, ProvideViaBorrow, Reach, Requests,
    View, ViewIter, WrittenBefore,
};
#[cfg(feature = "macro")]
pub use nject_macro::{
    InjectableHelperAttr, ModuleHelperAttr, ProviderHelperAttr, ScopeHelperAttr,
};

/// Creates the value of the `Key`-th export of a module (`At<N>` from 1), in the order they are
/// written: on its struct, then on its fields.
///
/// `Key` tells the exports apart: types alone could overlap for some generic args (ex: `T` and
/// `u8` exported by a `Module<T>`).
#[doc(hidden)]
pub trait RefInjectable<'prov, Key, Value, Provider, Slot> {
    fn inject(&'prov self, provider: &'prov Provider) -> Value;
}

/// Check explicit decorator inputs after Rust has resolved aliases and associated types.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`Previous<{Self}>` must match the factory output `{Output}`",
    note = "use `{Self}` directly for an ordinary dependency, or `Previous<{Output}>` to wrap the preceding source"
)]
pub trait PreviousOf<Output> {
    const CHECK: ();
}

impl<T> PreviousOf<T> for T {
    const CHECK: () = ();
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

/// A module whose caches don't take inputs from the importing provider. Check the resolved
/// module type so aliases and generic imports have the same rules as explicit references.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "module `{Self}` has a `#[lazy]` factory with provider inputs and must be imported by value",
    note = "a borrowed module can be shared by providers with different inputs; move the module into the provider or use a factory without inputs"
)]
pub trait BorrowableModule {}

impl<P, M: AsModule<P>> AsModule<P> for &M
where
    M::Module: BorrowableModule,
{
    type Module = M::Module;
    #[inline]
    fn as_module(&self) -> &Self::Module {
        M::as_module(self)
    }
}

impl<P, M: AsModule<P>> AsModule<P> for &mut M
where
    M::Module: BorrowableModule,
{
    type Module = M::Module;
    #[inline]
    fn as_module(&self) -> &Self::Module {
        M::as_module(self)
    }
}
