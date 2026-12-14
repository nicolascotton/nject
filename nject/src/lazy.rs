//! `Lazy<T>`, the type of a `#[lazy]` field, and the selection of the values it gives.
//!
//! A lazy value is cached in its field, shared by everything giving it: the provider or module
//! holding it, its scopes, and the views of its `#[provide]` bodies (see `crate::view`). Its
//! factory inputs are therefore resolved by the provider owning the field, whatever requests it: a
//! module's export with `OwnerOf`. With bodies using `self`, from its view before them
//! (`OwnerView`): its inputs never reach these bodies, so a chain of bodies and lazy values can't
//! come back to one already running. Lazy values requesting each other do so through bounds: a
//! cycle among them fails to compile.
//!
//! While a struct is being created, its temporary provider (see `crate::partial`) and `init!`
//! don't give a lazy value: it would be created from the sources of the moment, rather than from
//! the complete provider (see `crate::type_selection::ModuleExports::EAGER_LAST`).

use crate::resolve::Nothing;
use crate::type_selection::{
    Bool, ExportTree, IterateExports, Last, LastBelow, Leaf, OfBorrow, same,
};
use crate::view::View;
use core::fmt;
use core::marker::{PhantomData, gca};

/// A value created on first use and cached: the type of a field marked `#[lazy]` on a provider,
/// a module or a scope, which then gives `&T` (see the `provider` and `module` macros).
///
/// The value is created by the factory of the `#[lazy(...)]` attribute on the first request for
/// `&T` (or the first value of an iteration over `&T` reaching it), then reused. Concurrent first
/// requests run the factory once: the others wait for it. If the factory panics, the value stays
/// uncreated and the next request runs it again.
///
/// A factory that asks for its own value, directly or through what it requests, waits for itself
/// forever, as with `std::sync::OnceLock::get_or_init`.
///
/// With the `std` feature (on by default), waiting threads block. Without it, they spin.
///
/// ```rust
/// use nject::{init, injectable, provider, Lazy};
/// use std::sync::atomic::{AtomicUsize, Ordering};
///
/// static CALLS: AtomicUsize = AtomicUsize::new(0);
///
/// struct Db;
///
/// #[injectable]
/// #[provider]
/// struct Provider {
///     #[lazy(|| {
///         CALLS.fetch_add(1, Ordering::SeqCst);
///         Db
///     })]
///     db: Lazy<Db>,
/// }
///
/// let provider: Provider = init!();
/// assert_eq!(CALLS.load(Ordering::SeqCst), 0);
/// let db: &Db = provider.provide();
/// assert!(std::ptr::eq(db, provider.provide::<&Db>()));
/// assert_eq!(CALLS.load(Ordering::SeqCst), 1);
/// ```
pub struct Lazy<T>(imp::Cell<T>);

impl<T> Lazy<T> {
    /// A `Lazy` whose value isn't created yet: what `init!` and an injected provider hold.
    #[inline]
    pub const fn uninit() -> Self {
        Self(imp::Cell::new())
    }

    /// A `Lazy` holding `value`, as if it had been created.
    #[inline]
    pub fn initialized(value: T) -> Self {
        Self(imp::Cell::from(value))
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

    /// The value, created with `init` if it hasn't been yet. Concurrent calls run one `init`:
    /// the others wait for its value. If `init` panics, the value stays uncreated and a later call
    /// runs its own `init`.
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

#[cfg(feature = "std")]
mod imp {
    pub(super) type Cell<T> = std::sync::OnceLock<T>;
}

/// Without `std`: a spin lock. The state goes from `UNINIT` to `INITIALIZING`, claimed by the one
/// thread creating the value, then to `READY`, published with a release store once the value is
/// written; or back to `UNINIT` if the factory panics. The value is only read after an acquire load
/// of `READY`, or by the thread that wrote it.
#[cfg(not(feature = "std"))]
mod imp {
    use core::cell::UnsafeCell;
    use core::marker::PhantomData;
    use core::mem::MaybeUninit;
    use core::panic::{RefUnwindSafe, UnwindSafe};
    use core::sync::atomic::{AtomicU8, Ordering};

    const UNINIT: u8 = 0;
    const INITIALIZING: u8 = 1;
    const READY: u8 = 2;

    pub(crate) struct Cell<T> {
        state: AtomicU8,
        value: UnsafeCell<MaybeUninit<T>>,
        // Owns a `T`, which it drops: `MaybeUninit` doesn't tell the drop check.
        marker: PhantomData<T>,
    }

    // SAFETY: see the module docs. Shared, the cell gives `&T` to every thread (`T: Sync`), and
    // the value is created on one thread and dropped on another (`T: Send`). Its auto `Send`
    // impl already requires `T: Send`.
    unsafe impl<T: Send + Sync> Sync for Cell<T> {}

    // As `std::sync::OnceLock`: a panicking factory leaves the cell uncreated.
    impl<T: RefUnwindSafe + UnwindSafe> RefUnwindSafe for Cell<T> {}

    impl<T> Cell<T> {
        #[inline]
        pub(crate) const fn new() -> Self {
            Self {
                state: AtomicU8::new(UNINIT),
                value: UnsafeCell::new(MaybeUninit::uninit()),
                marker: PhantomData,
            }
        }

        #[inline]
        pub(crate) fn get(&self) -> Option<&T> {
            match self.state.load(Ordering::Acquire) {
                // SAFETY: `READY` is stored after the value is written, never changes after, and
                // was loaded with acquire.
                READY => Some(unsafe { (*self.value.get()).assume_init_ref() }),
                _ => None,
            }
        }

        #[inline]
        pub(crate) fn get_or_init(&self, init: impl FnOnce() -> T) -> &T {
            match self.get() {
                Some(value) => value,
                None => self.initialize(init),
            }
        }

        /// Creates the value, or waits for the thread creating it. Out of line: a request for a
        /// value already created is then a load and a branch.
        #[cold]
        #[inline(never)]
        fn initialize(&self, init: impl FnOnce() -> T) -> &T {
            loop {
                match self.state.compare_exchange_weak(
                    UNINIT,
                    INITIALIZING,
                    Ordering::Acquire,
                    Ordering::Acquire,
                ) {
                    Ok(_) => {
                        // Back to `UNINIT` if `init` panics: a later call creates the value.
                        let reset = Reset(&self.state);
                        let value = init();
                        // SAFETY: this thread claimed the cell: no other thread reads or writes the
                        // value before `READY`.
                        let value = unsafe { (*self.value.get()).write(value) };
                        core::mem::forget(reset);
                        self.state.store(READY, Ordering::Release);
                        return value;
                    }
                    // SAFETY: as in `get`.
                    Err(READY) => return unsafe { (*self.value.get()).assume_init_ref() },
                    // Another thread is creating the value. A weak exchange can also fail
                    // spuriously on `UNINIT`.
                    Err(_) => {
                        while self.state.load(Ordering::Relaxed) == INITIALIZING {
                            core::hint::spin_loop();
                        }
                    }
                }
            }
        }
    }

    impl<T> From<T> for Cell<T> {
        #[inline]
        fn from(value: T) -> Self {
            Self {
                state: AtomicU8::new(READY),
                value: UnsafeCell::new(MaybeUninit::new(value)),
                marker: PhantomData,
            }
        }
    }

    impl<T> Drop for Cell<T> {
        #[inline]
        fn drop(&mut self) {
            if *self.state.get_mut() == READY {
                // SAFETY: `READY`: the value is created, and the cell is exclusively borrowed.
                unsafe { self.value.get_mut().assume_init_drop() }
            }
        }
    }

    /// Resets the cell being initialized to `UNINIT` when dropped, unless forgotten: when the
    /// factory panics.
    struct Reset<'a>(&'a AtomicU8);

    impl Drop for Reset<'_> {
        #[inline]
        fn drop(&mut self) {
            self.0.store(UNINIT, Ordering::Release);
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
/// `crate::view::View`) those of its provider. A provider with `#[provide]` bodies using `self`
/// gives its `OwnerView`.
#[doc(hidden)]
pub trait OwnerOf<'p, M> {
    /// The provider owning `M`, or its `OwnerView`.
    type Owner;
    /// The provider owning `M`, or its `OwnerView`.
    fn owner(&'p self) -> &'p Self::Owner;
}

/// A provider `P`, resolving the factory inputs of its `#[lazy]` values and of its modules': a view
/// before its `#[provide]`s (see `crate::view::View`), which reaches none of its bodies using
/// `self`. These bodies come back to their provider only through the views after them: a chain of
/// lazy values and bodies can't come back to one already running.
pub type OwnerView<P> = View<P, for<'b> fn(&'b ()) -> Nothing, 0>;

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
