//! A fold walks the remaining range of the source tree once. The offsets passed down to
//! a child are relative to its own matches, so empty branches don't evaluate factories.
//!
//! The accumulator decides whether the walk goes on (see `Flow`): `Iter::try_fold` stops at
//! the first break without creating the values after it, like the `next` it replaces.

use core::ops::ControlFlow;

#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct Traversal<const REVERSE: bool> {
    pub(crate) start: usize,
    pub(crate) end: usize,
}

/// The accumulator of a traversal, which can end it before the next value is created.
#[doc(hidden)]
pub trait Flow {
    fn done(&self) -> bool;
}

/// The accumulator of `Iterator::fold`: it visits every value.
pub(crate) struct Always<B>(pub(crate) B);

impl<B> Flow for Always<B> {
    #[inline(always)]
    fn done(&self) -> bool {
        false
    }
}

/// The accumulator of `Iterator::try_fold`: it stops at the first break.
pub(crate) struct Until<C, B>(pub(crate) ControlFlow<C, B>);

impl<C, B> Flow for Until<C, B> {
    #[inline(always)]
    fn done(&self) -> bool {
        self.0.is_break()
    }
}

impl<const REVERSE: bool> Traversal<REVERSE> {
    /// Whether nothing is left to visit, by the range or the accumulator.
    #[inline(always)]
    pub(crate) fn over(&self, acc: &impl Flow) -> bool {
        self.start == self.end || acc.done()
    }

    #[inline(always)]
    pub(crate) fn split(self, mid: usize) -> (Self, Self) {
        let left = Self {
            start: self.start.min(mid),
            end: self.end.min(mid),
        };
        let right = Self {
            start: self.start.saturating_sub(mid),
            end: self.end.saturating_sub(mid),
        };
        (left, right)
    }

    #[inline(always)]
    pub(crate) fn fold<B: Flow, T>(
        self,
        mut acc: B,
        f: &mut impl FnMut(B, T) -> B,
        mut nth: impl FnMut(usize) -> Option<T>,
    ) -> B {
        for i in self.start..self.end {
            if acc.done() {
                break;
            }
            let index = if REVERSE {
                self.end - 1 - (i - self.start)
            } else {
                i
            };
            if let Some(value) = nth(index) {
                acc = f(acc, value);
            }
        }
        acc
    }
}
