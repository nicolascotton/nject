//! `Lazy<T>` and `LazyLock<T>`, the types of a `#[lazy]` field, and the selection of the values
//! they give.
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
use crate::type_selection::{ExportTree, IterateExports, Last, LastBelow, Leaf, OfBorrow, same};
use crate::view::View;
use core::cell::OnceCell;
use core::fmt;
use core::marker::PhantomData;

/// A value created on first use and cached: the type of a field marked `#[lazy]` on a provider,
/// a module or a scope, which then gives `&T` (see the `provider` and `module` macros).
///
/// The value is created by the factory of the `#[lazy(...)]` attribute on the first request for
/// `&T` (or the first value of an iteration over `&T` reaching it), then reused. If the factory
/// panics, the next request retries initialization.
///
/// Like [`OnceCell`], `Lazy<T>` is single-threaded. A provider containing one is not [`Sync`],
/// even when `T` is: use [`LazyLock<T>`](crate::LazyLock) (with the `std` feature) for a provider
/// shared between threads.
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

/// [`Lazy`] for a provider shared between threads: the type of a `#[lazy]` field, which then gives
/// `&T`, created by the first thread requesting it while the others wait.
///
/// It uses [`std::sync::OnceLock`], so it needs the `std` feature. If the factory panics, the next
/// request retries. As with [`Lazy`], requesting the value again from its own factory panics, rather
/// than waiting for itself: nject rejects such cycles at compile time, except through code calling
/// the concrete provider's methods.
///
/// ```rust
/// use nject::{LazyLock, init, injectable, provider};
///
/// struct Db;
///
/// #[injectable]
/// #[provider]
/// struct Provider {
///     #[lazy(|| Db)]
///     db: LazyLock<Db>,
/// }
///
/// let provider: Provider = init!();
/// let first = std::thread::scope(|s| {
///     let a = s.spawn(|| provider.provide::<&Db>() as *const Db as usize);
///     let b = s.spawn(|| provider.provide::<&Db>() as *const Db as usize);
///     (a.join().unwrap(), b.join().unwrap())
/// });
/// assert_eq!(first.0, first.1);
/// ```
#[cfg(feature = "std")]
pub struct LazyLock<T> {
    cell: std::sync::OnceLock<T>,
    /// The thread running the factory (see `thread`), or zero. `OnceLock` makes a request from
    /// that thread wait for itself: it is reported instead.
    creator: core::sync::atomic::AtomicUsize,
}

#[cfg(feature = "std")]
impl<T> LazyLock<T> {
    /// A `LazyLock` whose value isn't created yet: what `init!` and an injected provider hold.
    #[inline]
    pub const fn uninit() -> Self {
        Self {
            cell: std::sync::OnceLock::new(),
            creator: core::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// A `LazyLock` holding `value`, as if it had been created.
    #[inline]
    pub fn initialized(value: T) -> Self {
        Self {
            cell: std::sync::OnceLock::from(value),
            creator: core::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// The value, if it has been created.
    #[inline]
    pub fn get(&self) -> Option<&T> {
        self.cell.get()
    }

    /// Whether the value has been created.
    #[inline]
    pub fn is_initialized(&self) -> bool {
        self.cell.get().is_some()
    }

    /// Returns the cached value, calling `init` only if the cell is empty. Other threads wait for
    /// the value while `init` runs.
    ///
    /// # Panics
    ///
    /// Propagates a panic from `init`, leaving the cell empty for a later attempt. Initializing the
    /// same cell again inside `init` panics, at the caller.
    #[inline]
    #[track_caller]
    pub fn get_or_init(&self, init: impl FnOnce() -> T) -> &T {
        match self.cell.get() {
            Some(value) => value,
            None => self.create(init),
        }
    }

    #[cold]
    #[track_caller]
    fn create(&self, init: impl FnOnce() -> T) -> &T {
        use core::sync::atomic::Ordering::Relaxed;
        // Only this thread stores its own id, so it reads back what it stored.
        let thread = thread();
        if self.creator.load(Relaxed) == thread {
            panic!("reentrant init: a `LazyLock` value was requested by its own factory");
        }
        self.cell.get_or_init(|| {
            // Cleared on return, and when `init` panics, so that a later request can retry.
            struct Creating<'a>(&'a core::sync::atomic::AtomicUsize);
            impl Drop for Creating<'_> {
                fn drop(&mut self) {
                    self.0.store(0, Relaxed);
                }
            }
            self.creator.store(thread, Relaxed);
            let _creating = Creating(&self.creator);
            init()
        })
    }
}

/// A nonzero id of the current thread, unique among running threads: the address of a thread
/// local. Its type has no destructor, so it is available even while the thread exits.
#[cfg(feature = "std")]
fn thread() -> usize {
    std::thread_local!(static THREAD: u8 = const { 0 });
    THREAD.with(|t| (t as *const u8).addr())
}

#[cfg(feature = "std")]
impl<T> Default for LazyLock<T> {
    #[inline]
    fn default() -> Self {
        Self::uninit()
    }
}

#[cfg(feature = "std")]
impl<T> From<T> for LazyLock<T> {
    #[inline]
    fn from(value: T) -> Self {
        Self::initialized(value)
    }
}

#[cfg(feature = "std")]
impl<T: fmt::Debug> fmt::Debug for LazyLock<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.get() {
            Some(value) => f.debug_tuple("LazyLock").field(value).finish(),
            None => f.write_str("LazyLock(<uninit>)"),
        }
    }
}

/// The cache of a `#[lazy]` field: `Lazy` or `LazyLock`. The macros call it rather than naming
/// either type, and it rejects any other type.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`#[lazy]` needs a field of type `nject::Lazy<T>` or `nject::LazyLock<T>`, not `{Self}`",
    label = "not a cache of nject",
    note = "`Lazy<T>` is single-threaded; `LazyLock<T>` (with the `std` feature) can be shared between threads"
)]
pub trait Cache: Sized {
    type Value;
    fn uninit() -> Self;
    fn get_or_init(&self, init: impl FnOnce() -> Self::Value) -> &Self::Value;
}

impl<T> Cache for Lazy<T> {
    type Value = T;
    #[inline(always)]
    fn uninit() -> Self {
        Self::uninit()
    }
    #[inline(always)]
    fn get_or_init(&self, init: impl FnOnce() -> T) -> &T {
        self.get_or_init(init)
    }
}

#[cfg(feature = "std")]
impl<T> Cache for LazyLock<T> {
    type Value = T;
    #[inline(always)]
    fn uninit() -> Self {
        Self::uninit()
    }
    // A cycle is reported at the field (see `nject_macro::lazy::value`).
    #[inline(always)]
    #[track_caller]
    fn get_or_init(&self, init: impl FnOnce() -> T) -> &T {
        self.get_or_init(init)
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

impl<'prov, T, M, P, S, F, const N: usize> IterateExports<'prov, T, M, P, S> for LazyLeaf<F, N>
where
    Leaf<F, N>: IterateExports<'prov, T, M, P, S>,
{
    const COUNT: usize = <Leaf<F, N> as IterateExports<'prov, T, M, P, S>>::COUNT;

    #[inline]
    fn nth(module: &'prov M, provider: &'prov P, index: usize) -> Option<T> {
        <Leaf<F, N> as IterateExports<'prov, T, M, P, S>>::nth(module, provider, index)
    }
}

/// The provider owning the import at position `M`, from a provider giving its exports: the module's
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
