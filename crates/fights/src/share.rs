//! How sure a share of a few uses is.

/// Fewer uses than this don't tell anything about how often something happens.
pub const FEWEST: usize = 5;

/// `some` out of `all`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Share {
    pub some: usize,
    pub all: usize,
}

impl Share {
    pub fn add(&mut self, counts: bool) {
        self.some += usize::from(counts);
        self.all += 1;
    }

    /// From 0 to 1, `None` when there are too few to tell.
    pub fn share(self) -> Option<f32> {
        (self.all >= FEWEST).then_some(self.some as f32 / self.all as f32)
    }

    /// Where the real share most likely is: the 90% [Wilson interval].
    ///
    /// [Wilson interval]: https://itl.nist.gov/div898/handbook/prc/section2/prc241.htm
    pub fn likely(self) -> Option<(f32, f32)> {
        const Z: f32 = 1.644_854;
        let share = self.share()?;
        let all = self.all as f32;
        let scale = 1. + Z * Z / all;
        let middle = (share + Z * Z / (2. * all)) / scale;
        let reach = Z * (share * (1. - share) / all + Z * Z / (4. * all * all)).sqrt() / scale;
        Some(((middle - reach).max(0.), (middle + reach).min(1.)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_of_few_uses_is_less_sure() {
        let likely = |some, all| Share { some, all }.likely().unwrap();
        // From a published table of Wilson score intervals: 50% of 10.
        let (low, high) = likely(5, 10);
        assert!((low - 0.2693).abs() < 0.001 && (high - 0.7307).abs() < 0.001);
        // Never hit in twenty uses isn't the same as never hits.
        let (low, high) = likely(0, 20);
        assert_eq!(low, 0.);
        assert!(high > 0.1);
        assert_eq!(Share { some: 4, all: 4 }.likely(), None);
    }
}
