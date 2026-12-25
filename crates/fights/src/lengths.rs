//! How long something usually lasts, when some of it was cut short.
use crate::Ticks;

/// How often something lasted for how long.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lengths(Vec<Length>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Length {
    ticks: Ticks,
    /// Whether something else ended it, so it would have lasted longer.
    cut: bool,
}

/// The middle of many lengths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Usual {
    Is(Ticks),
    /// Too many were cut short to know more.
    AtLeast(Ticks),
}

impl Usual {
    pub fn ticks(self) -> Ticks {
        match self {
            Self::Is(ticks) | Self::AtLeast(ticks) => ticks,
        }
    }
}

impl Lengths {
    pub fn add(&mut self, ticks: Ticks, cut: bool) {
        self.0.push(Length { ticks, cut });
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// How many nothing cut short.
    pub fn whole(&self) -> usize {
        self.0.iter().filter(|length| !length.cut).count()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The shortest one that nothing cut short.
    pub fn shortest(&self) -> Option<Ticks> {
        let whole = self.0.iter().filter(|length| !length.cut);
        whole.map(|length| length.ticks).min()
    }

    /// Half of them last longer than this. Those that were cut short count for as
    /// long as they lasted: this is the median of the [Kaplan–Meier estimate].
    ///
    /// [Kaplan–Meier estimate]: https://en.wikipedia.org/wiki/Kaplan%E2%80%93Meier_estimator
    pub fn usual(&self) -> Option<Usual> {
        // One that was cut short outlasted a whole one of the same length.
        let mut lengths = self.0.clone();
        lengths.sort_unstable();
        let mut lasting = 1.;
        for (before, length) in lengths.iter().enumerate() {
            if length.cut {
                continue;
            }
            let left = (lengths.len() - before) as f64;
            lasting *= 1. - 1. / left;
            // Dividing leaves tiny differences.
            if lasting <= 0.5 + 1e-9 {
                return Some(Usual::Is(length.ticks));
            }
        }
        Some(Usual::AtLeast(lengths.last()?.ticks))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usual(lengths: &[(Ticks, bool)]) -> Option<Usual> {
        let mut all = Lengths::default();
        for &(ticks, cut) in lengths {
            all.add(ticks, cut);
        }
        all.usual()
    }

    #[test]
    fn what_was_cut_short_counts_for_as_long_as_it_lasted() {
        assert_eq!(usual(&[]), None);
        assert_eq!(
            usual(&[(3, false), (1, false), (2, false)]),
            Some(Usual::Is(2))
        );
        // The weeks of remission with 6-MP in Freireich et al. (1963), the usual
        // example of this estimate. Its median is 23.
        let whole = [6, 6, 6, 7, 10, 13, 16, 22, 23];
        let cut = [6, 9, 10, 11, 17, 19, 20, 25, 32, 32, 34, 35];
        let all: Vec<_> = whole
            .map(|weeks| (weeks, false))
            .into_iter()
            .chain(cut.map(|weeks| (weeks, true)))
            .collect();
        assert_eq!(usual(&all), Some(Usual::Is(23)));
        assert_eq!(
            usual(&[(1, false), (4, true), (5, true)]),
            Some(Usual::AtLeast(5))
        );
    }
}
