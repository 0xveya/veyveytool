//! A limit on what one file may unfold into.
use anyhow::{Context, Result};
use std::cell::Cell;

/// Checking that a count fits the file isn't enough: many records may refer to
/// one other record, so that a small file unfolds into gigabytes. Everything
/// that is decoded takes from the budget, each time it is.
pub struct Budget(Cell<usize>);

impl Budget {
    pub fn new(limit: usize) -> Self {
        Self(Cell::new(limit))
    }

    #[inline]
    pub fn take(&self, amount: usize) -> Result<()> {
        let left = self.0.get().checked_sub(amount);
        self.0
            .set(left.context("the file refers to the same data too often")?);
        Ok(())
    }

    pub fn left(&self) -> usize {
        self.0.get()
    }
}

#[cfg(test)]
mod tests {
    use super::Budget;

    #[test]
    fn what_was_taken_is_gone() {
        let budget = Budget::new(10);
        budget.take(4).unwrap();
        assert_eq!(budget.left(), 6);
        assert!(budget.take(7).is_err());
        budget.take(6).unwrap();
        assert!(budget.take(1).is_err());
    }
}
