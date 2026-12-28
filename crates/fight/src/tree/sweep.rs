//! Sampling the fight along distance and around the boss, and merging
//! neighbours that give the same answer.
use super::Range;

/// A stretch of distance with one answer.
#[derive(Debug, PartialEq)]
pub(super) struct Band<K, T> {
    pub from: f32,
    /// `None` for "and beyond".
    pub to: Option<f32>,
    /// What neighbours are compared by.
    pub key: K,
    pub value: T,
}

pub(super) struct Sweep {
    pub end: f32,
    pub step: f32,
    /// Find where exactly the answer changes between two samples.
    pub exact: bool,
}

impl Sweep {
    /// Sample from 0 to `end`. A sample like the band before it is folded
    /// into it with `join`.
    pub(super) fn bands<K, T>(
        &self,
        sample: impl Fn(f32) -> (K, T),
        same: impl Fn(&K, &K) -> bool,
        mut join: impl FnMut(&mut T, T),
    ) -> Vec<Band<K, T>> {
        let mut out: Vec<Band<K, T>> = Vec::new();
        let mut d = 0.0;
        while d <= self.end + 1e-3 {
            let (key, value) = sample(d);
            match out.last_mut() {
                Some(last) if same(&last.key, &key) => {
                    last.to = Some(d + self.step);
                    join(&mut last.value, value);
                }
                previous => {
                    let mut from = d;
                    if self.exact
                        && let Some(last) = previous
                    {
                        from = boundary(d - self.step, d, |x| same(&sample(x).0, &last.key));
                        last.to = Some(from);
                    }
                    out.push(Band {
                        from,
                        to: Some(d + self.step),
                        key,
                        value,
                    });
                }
            }
            d += self.step;
        }
        if let Some(last) = out.last_mut() {
            last.to = None;
        }
        out
    }
}

/// The point between `lo` (where `before` holds) and `hi` (where it does
/// not) where it stops holding, to a hundredth.
fn boundary(mut lo: f32, mut hi: f32, before: impl Fn(f32) -> bool) -> f32 {
    for _ in 0..10 {
        let mid = (lo + hi) / 2.0;
        if before(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    // `<= 10` holds at 10 itself: report 10, not 10.01.
    let r = (lo * 100.0).round() / 100.0;
    if (r - lo.round()).abs() < 0.02 {
        lo.round()
    } else {
        r
    }
}

/// Degrees between the directions sampled around the boss.
pub(super) const ARC_STEP: f32 = 30.0;

/// Neighbouring directions with one answer, `from..to` degrees clockwise
/// from the boss's front (may pass 360).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Arc {
    pub from: f32,
    pub to: f32,
    /// A direction inside that was sampled.
    probe: f32,
}

impl Arc {
    /// The sampled direction to describe the arc by: the one in its middle.
    pub(super) fn direction(&self) -> f32 {
        if self.to - self.from >= 359.0 {
            return 0.0;
        }
        let mid = self.from + (self.to - self.from) / 2.0;
        let snapped = (mid / ARC_STEP).round() * ARC_STEP;
        if snapped >= self.from && snapped <= self.to {
            snapped.rem_euclid(360.0)
        } else {
            self.probe
        }
    }
}

/// Merge the answers for directions [`ARC_STEP`] apart into arcs, the ones
/// in front of the boss first.
pub(super) fn arcs<S>(samples: &[S], same: impl Fn(&S, &S) -> bool) -> Vec<Arc> {
    let n = samples.len();
    let Some(start) = (0..n).find(|&i| !same(&samples[i], &samples[(i + n - 1) % n])) else {
        return vec![Arc {
            from: 0.0,
            to: 360.0,
            probe: 0.0,
        }];
    };
    let mut out = Vec::new();
    let mut first = 0;
    for step in 1..=n {
        let from = (start + first) % n;
        // `same` may hold for the last and the first direction even though the
        // arc between them changed bit by bit: the circle still ends here.
        if step == n || !same(&samples[(start + step) % n], &samples[from]) {
            let edge = from as f32 * ARC_STEP - ARC_STEP / 2.0;
            out.push(Arc {
                from: edge,
                to: edge + (step - first) as f32 * ARC_STEP,
                probe: from as f32 * ARC_STEP,
            });
            first = step;
        }
    }
    out.sort_by_key(|arc| {
        let mid = (arc.from + (arc.to - arc.from) / 2.0).rem_euclid(360.0);
        ((mid + 45.0).rem_euclid(360.0) * 10.0) as i32
    });
    out
}

/// Whether two distance splits read the same to a player.
pub fn same_ranges(a: &[Range], b: &[Range]) -> bool {
    let picks = |r: &Range| -> Picks {
        r.acts
            .iter()
            .map(|(act, chance)| (*act, percent(*chance)))
            .collect()
    };
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            let idle = !x.acts.is_empty() || x.idle == y.idle;
            x.from == y.from && x.to == y.to && idle && close(&picks(x), &picks(y))
        })
}

pub(super) fn percent(chance: f64) -> u32 {
    (chance * 100.0).round() as u32
}

/// Act odds rounded to whole percents, for merging.
pub(super) type Picks = Vec<(u32, u32)>;

/// Whether two picks are the same to a player: at most 8% of the picks
/// move between acts (rounding wiggle from cooldowns and ranges).
pub(super) fn close(a: &Picks, b: &Picks) -> bool {
    let mut moved = 0u32;
    for (act, p) in a {
        let q = b.iter().find(|(x, _)| x == act).map_or(0, |(_, q)| *q);
        moved += p.abs_diff(q);
    }
    for (act, q) in b {
        if !a.iter().any(|(x, _)| x == act) {
            moved += q;
        }
    }
    moved <= 16
}

pub(super) fn close_all(a: &[Picks], b: &[Picks]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| close(x, y))
}

#[cfg(test)]
mod tests;
