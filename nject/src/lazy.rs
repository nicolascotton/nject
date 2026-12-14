//! `Lazy<T>`, the type of a `#[lazy]` field, and the selection of the values it gives.
//!
//! A lazy value is cached in its field, shared by everything giving it: the provider or module
//! holding it, its scopes, and the views of its `#[provide]` bodies (see `crate::view`). Its
//! factory inputs are therefore resolved by the provider owning the field, whatever requests it: a
//! module's export with `OwnerOf`. From a body using `self`, `OwnerView` restores the owner's
//! source selection but keeps the limit on the bodies it can reach. Each such body entered
//! lowers that limit. Lazy values requesting each other through inputs do so through bounds:
//! a cycle among them fails to compile.
//!
//! While a struct is being created, its temporary provider (see `crate::partial`) and `init!`
//! don't give a lazy value: it would be created from the sources of the moment, rather than from
//! the complete provider (see `crate::type_selection::ModuleExports::EAGER_LAST`).

use crate::resolve::Nothing;
use crate::type_selection::{
    Bool, ExportTree, IterateExports, Last, LastBelow, Leaf, OfBorrow, same,
};
use crate::view::View;
use core::cell::OnceCell;
use core::fmt;
use core::marker::{PhantomData, gca};

/// A value created on first use and cached: the type of a field marked `#[lazy]` on a provider,
/// a module or a scope, which then gives `&T` (see the `provider` and `module` macros).
///
/// The value is created by the factory of the `#[lazy(...)]` attribute on the first request for
/// `&T` (or the first value of an iteration over `&T` reaching it), then reused. If the factory
/// panics, the next request retries initialization.
///
/// Like [`OnceCell`], `Lazy<T>` is single-threaded. A provider containing one is not [`Sync`],
/// even when `T` is.
///
/// ```rust
/// use nject::{init, injectable, provider, Lazy};
///
/// struct Db;
///
/// #[injectable]
/// #[provider]
/// struct Provider {
///     #[lazy(|| Db)]
///     db: Lazy<Db>,
/// }
///
/// let provider: Provider = init!();
/// assert!(!provider.db.is_initialized());
/// let db: &Db = provider.provide();
/// assert!(provider.db.is_initialized());
/// assert!(std::ptr::eq(db, provider.provide::<&Db>()));
/// ```
pub struct Lazy<T>(OnceCell<T>);

impl<T> Lazy<T> {
    /// A `Lazy` whose value isn't created yet: what `init!` and an injected provider hold.
    #[inline]
    pub const fn uninit() -> Self {
        Self(OnceCell::new())
    }

    /// A `Lazy` holding `value`, as if it had been created.
    #[inline]
    pub fn initialized(value: T) -> Self {
        Self(OnceCell::from(value))
    }

    /// The value, if it has been created.
    #[inline]
    pub fn get(&self) -> Option<&T> {
        self.0.get()
    }

    /// Whether the value has been created.
    #[inline]
    pub fn is_initialized(&self) -> bool {
        self.0.get().is_some()
    }

    /// Returns the cached value, calling `init` only if the cell is empty.
    ///
    /// # Panics
    ///
    /// Propagates a panic from `init`, leaving the cell empty for a later attempt.
    /// Initializing the same cell again inside `init` panics.
    #[inline]
    pub fn get_or_init(&self, init: impl FnOnce() -> T) -> &T {
        self.0.get_or_init(init)
    }
}

impl<T> Default for Lazy<T> {
    #[inline]
    fn default() -> Self {
        Self::uninit()
    }
}

impl<T> From<T> for Lazy<T> {
    #[inline]
    fn from(value: T) -> Self {
        Self::initialized(value)
    }
}

impl<T: fmt::Debug> fmt::Debug for Lazy<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.get() {
            Some(value) => f.debug_tuple("Lazy").field(value).finish(),
            None => f.write_str("Lazy(<uninit>)"),
        }
    }
}

/// A module's `#[lazy]` field: an export (see `Leaf`) that a temporary provider and `init!` don't
/// give (see `ExportTree::EAGER_LAST`).
pub struct LazyLeaf<F, const N: usize>(PhantomData<fn() -> F>);

impl<T, C, F: OfBorrow<C>, const N: usize> ExportTree<T, C> for LazyLeaf<F, N> {
    const LAST: usize = if same::<T, F::Value>() { N } else { 0 };
    const FIXED_LAST: usize = <Leaf<F, N> as ExportTree<T, C>>::FIXED_LAST;
    const EAGER_LAST: usize = 0;
    const EAGER_FIXED_LAST: usize = 0;
}

const impl<T, C, F: OfBorrow<C>, const N: usize> LastBelow<T, C> for LazyLeaf<F, N> {
    fn last_below(bound: usize) -> Last {
        <Leaf<F, N> as LastBelow<T, C>>::last_below(bound)
    }
}

impl<'prov, T, M, P, F, const N: usize> IterateExports<'prov, T, M, P> for LazyLeaf<F, N>
where
    Leaf<F, N>: IterateExports<'prov, T, M, P>,
{
    const COUNT: usize = <Leaf<F, N> as IterateExports<'prov, T, M, P>>::COUNT;

    #[inline]
    fn nth(module: &'prov M, provider: &'prov P, index: usize) -> Option<T> {
        <Leaf<F, N> as IterateExports<'prov, T, M, P>>::nth(module, provider, index)
    }
}

/// The provider owning the imported module `M`, from a provider giving its exports: the module's
/// `#[lazy]` exports resolve their factory inputs with it (see the module docs). A provider owns
/// its modules; a scope its own, and its provider those of the provider; a view (see
/// `crate::view::View`) those of its provider. `LIMIT` is the position of the requesting body
/// using `self`, or unbounded for a direct request.
#[doc(hidden)]
pub trait OwnerOf<'p, M, const LIMIT: usize = { usize::MAX }> {
    /// The provider owning `M`, or its `OwnerView`.
    type Owner;
    /// The provider owning `M`, or its `OwnerView`.
    fn owner(&'p self) -> &'p Self::Owner;
}

/// A factory gets the owner's last sources, even for the type of the body requesting it. Erase
/// that type (`Nothing`), but keep the body's position for `Reach` to prevent reentry.
pub type OwnerView<P, const LIMIT: usize> = View<P, for<'b> fn(&'b ()) -> Nothing, LIMIT>;

/// Whether a provider imports the module `M`, for its scopes (see `OwnerOf`). A const of the
/// provider, rather than an associated type: its modules can be private.
#[doc(hidden)]
pub trait ImportsModule<M> {
    /// Whether it imports `M`.
    const IMPORTS: bool;
}

const IMPORTS<M, P: ImportsModule<M>>: bool = P::IMPORTS;

/// `ImportsModule`, as a type: `Bool<imports>`.
#[doc(hidden)]
pub trait ImportsModuleKey<M> {
    /// `Bool<imports>`.
    type Found;
}

impl<M, P: ImportsModule<M>> ImportsModuleKey<M> for P {
    type Found = Bool<{ gca!(IMPORTS::<M, P>) }>;
}

/// The owner of a module `M` given by a scope, whose own modules are owned by `O` (the scope or its
/// `OwnerView`), and whose provider is `R` (see `OwnerOf`), by whether `R` imports it.
#[doc(hidden)]
pub trait ScopeOwner<'p, M, O, R> {
    /// `R`'s owner of `M`, or `O`.
    type Owner;
    /// The owner, from the scope's and its provider.
    fn owner(own: &'p O, root: &'p R) -> &'p Self::Owner;
}

impl<'p, M, O, R: OwnerOf<'p, M>> ScopeOwner<'p, M, O, R> for Bool<true> {
    type Owner = R::Owner;

    #[inline(always)]
    fn owner(_: &'p O, root: &'p R) -> &'p R::Owner {
        root.owner()
    }
}

impl<'p, M, O, R> ScopeOwner<'p, M, O, R> for Bool<false> {
    type Owner = O;

    #[inline(always)]
    fn owner(own: &'p O, _: &'p R) -> &'p O {
        own
    }
}
