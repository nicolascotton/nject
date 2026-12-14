//! Lookup of local sources. A const scan replaces a trait proof per leaf and per request.
//! Modules keep their types private; imports and iteration still use the balanced trees.

use crate::type_selection::{ExportTree, Last, LastBelow};
use core::{any::TypeId, marker::PhantomData, mem::type_info};

/// Compile-time selection among the local sources of `S`.
pub struct Table<S>(PhantomData<S>);

#[doc(hidden)]
pub trait Records<C> {
    const VALUES: &'static [Record];
}

#[doc(hidden)]
pub struct Record {
    pub id: TypeId,
    pub number: usize,
    pub long: bool,
    pub lazy: bool,
    pub names_borrow: bool,
}

// Walk backwards so a decorator can start at the previous source. `fixed` can refer to an
// earlier source than `number`, so stop only once both have been found.
const fn last<T, C, S: Records<C>>(below: usize, eager: bool) -> Last {
    let id = type_info::of::<T>();
    let items = S::VALUES;
    let mut i = items.len();
    let mut result = Last::NONE;
    while i > 0 {
        i -= 1;
        let item = &items[i];
        if item.number < below && !(item.lazy && eager) && item.id == id {
            if result.number == 0 {
                result.number = item.number;
                result.borrow = item.long;
            }
            if !item.names_borrow {
                result.fixed = item.number;
                break;
            }
        }
    }
    result
}

impl<T, C, S: Records<C>> ExportTree<T, C> for Table<S> {
    const LAST: usize = last::<T, C, S>(usize::MAX, false).number;
    const BORROW: bool = last::<T, C, S>(usize::MAX, false).borrow;
    const FIXED_LAST: usize = last::<T, C, S>(usize::MAX, false).fixed;
    const EAGER_LAST: usize = last::<T, C, S>(usize::MAX, true).number;
    const EAGER_BORROW: bool = last::<T, C, S>(usize::MAX, true).borrow;
    const EAGER_FIXED_LAST: usize = last::<T, C, S>(usize::MAX, true).fixed;
}

const impl<T, C, S: Records<C>> LastBelow<T, C> for Table<S> {
    fn last_below(bound: usize) -> Last {
        last::<T, C, S>(bound, false)
    }
}
