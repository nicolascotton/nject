//! A fold walks the remaining range of the source tree once. The offsets passed down to
//! a child are relative to its own matches, so empty branches don't evaluate factories.

#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct Traversal<const REVERSE: bool> {
    pub(crate) start: usize,
    pub(crate) end: usize,
}

impl<const REVERSE: bool> Traversal<REVERSE> {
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
    pub(crate) fn fold<B, T>(
        self,
        mut acc: B,
        f: &mut impl FnMut(B, T) -> B,
        mut nth: impl FnMut(usize) -> Option<T>,
    ) -> B {
        for i in self.start..self.end {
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
