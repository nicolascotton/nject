//! The items that the generated code names, or that compile errors show.
//! They are not part of the public API: they can change in any release.

#[cfg(feature = "messaging")]
pub use crate::__nject_opaque as opaque;
use crate::Provider;
#[cfg(feature = "messaging")]
pub use crate::event::{
    Await, Both, Call, Combine, Count, Dedup, Either, Events, Except, Group, JoinRun, JoinRunNow,
    JoinSteps, KeepGroup, LeafRun, LeafRunNow, LeafSteps, Machine, Nil, Outcome, Run, RunNow, Skip,
    Steps, Stop, Storage, Sub, Subscribers, Subscription, Subscriptions, WithoutGroup, distinct,
    event_id, publish, subscriber_id,
};
pub use crate::init_context::{
    Binding, EagerValues, FinishBinding, Listed, Pair, Standalone, Take, WithModules, can_assemble,
    import,
};
pub use crate::lazy::{Cache, LazyLeaf, OwnerOf, OwnerView};
pub use crate::lookup::{Record, Records, Table};
#[cfg(feature = "messaging")]
pub use crate::message::{Itself, Returned};
pub use crate::nested::{
    Active, ChooseTree, Context, EagerChild, EagerVia, Local, LocalValues, Mounted, Phase, ReExport,
};
pub use crate::partial::{
    Before, Fields, InScope, Index, Precedes, SelectBefore, SelectFieldsBounded, Values, value_id,
};
pub use crate::resolve::{
    Action, Bound, Dep, ExportBefore, ExportInput, ExportKey, FieldKeyFrom, FieldSources, Forward,
    InView, Inject, Input, KeyFrom, KeyOf, Merge, NoBound, NoRequest, Nothing, Number, OuterKey,
    Own, Partial, Previous, Request, Resolve, SelectBounded, Selection, Sources, ViewBound,
    Written, resolve, with_input, with_written,
};
pub use crate::sequence::{
    Collection, EagerImport, Earlier, EarlierExports, EarlierImports, EarlierOf, ExportPrefix,
    ExportValues, FieldValue, Preceding, Prefix, PriorImport, Sequence, StageValues, Staged,
};
pub use crate::short::{
    LongLeaf, ModuleKeyEager, ModuleKeyShort, ModuleProvideEager, ModuleProvideEagerShort,
    ModuleProvideShort, ProvideAtBorrow, RefInjectableBorrow, RefShort, ShortModuleLeaf,
};
pub use crate::traversal::{Flow, Traversal};
pub use crate::type_selection::{
    At, Bool, Empty, ExportTree, ImportAt, IterateExports, IterateModule, IterateSources,
    IterateTree, Last, LastBelow, Leaf, LeafIs, ModuleExports, ModuleKey, ModuleLeaf,
    ModuleProvide, Node, OfBorrow, ProvideAt, names_borrow,
};
pub use crate::view::{
    BelowOwn, ImportVia, IterateVia, IteratedBelow, ProvideVia, ProvideViaBorrow, Reach, Requests,
    View, WrittenBefore,
};
#[cfg(feature = "macro")]
pub use nject_macro::{
    InjectableHelperAttr, ModuleHelperAttr, ProviderHelperAttr, ScopeHelperAttr,
};

/// A type written as a function of the provider borrow `F` (ex: `fn(&()) -> &Config`, see
/// `OfBorrow`), at the borrow `'prov`. `#[handler]` writes the dependencies and the output of a
/// handler with it: their elided lifetimes, including those hidden in paths (ex: `View` for a
/// `View<'a>`), borrow the provider, as in factory inputs.
#[cfg(feature = "messaging")]
#[doc(hidden)]
pub type AtBorrow<'prov, F> = <F as OfBorrow<&'prov ()>>::Value;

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

/// Checks that an input written `All<T>` names `nject::All`. The macros replace the input, so
/// this check also keeps the import used.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not `nject::All`",
    label = "a factory input named `All` gets every source of its type",
    note = "import `nject::All`, or qualify a type of your own named `All` (ex: `self::All<T>`)"
)]
pub trait IsAll {
    const CHECK: ();
}

impl<T> IsAll for crate::All<T> {
    const CHECK: () = ();
}

/// Checks that an input written `Previous<T>` names `nject::Previous` (see `IsAll`).
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not `nject::Previous`",
    label = "a factory input named `Previous` gets the previous source of the type its factory gives",
    note = "import `nject::Previous`, or qualify a type of your own named `Previous` (ex: `self::Previous<T>`)"
)]
pub trait IsPrevious {
    const CHECK: ();
}

impl<T> IsPrevious for crate::Previous<T> {
    const CHECK: () = ();
}

/// The type `T`, written so the macros don't read it as factory syntax (ex: a user type named
/// `All` requested by a bare `#[lazy]` field). Unlike a group, it survives being re-parsed.
#[doc(hidden)]
pub type Verbatim<T> = T;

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
    message = "module `{Self}` has a `#[lazy]` factory with provider inputs and needs a single owner",
    note = "import the module by value under one provider; borrowed modules and dual-role provider/modules can share only caches without provider inputs"
)]
pub trait BorrowableModule<C = ()> {}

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
