//! How much health all bosses of a fight had left at any moment.
use crate::Ticks;

/// What was noted of one boss's health.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BossHealth {
    pub thing: u32,
    /// The NPC parameter.
    pub param: u32,
    pub max: i64,
    /// Oldest first.
    pub changes: Vec<(Ticks, i64)>,
}

/// Health that has to be taken once. Two forms of a boss share it when the
/// later one appears with what the earlier one had left.
#[derive(Clone, Debug, PartialEq)]
struct Pool {
    params: Vec<u32>,
    max: i64,
    changes: Vec<(Ticks, i64)>,
}

impl Pool {
    fn left(&self, at: Ticks) -> i64 {
        let next = self.changes.partition_point(|change| change.0 <= at);
        match next.checked_sub(1) {
            Some(last) => self.changes[last].1.clamp(0, self.max),
            // Not here yet, so nothing was taken from it.
            None => self.max,
        }
    }
}

/// The health of everyone who is a boss in one fight.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Health(Vec<Pool>);

impl Health {
    pub fn new(bosses: &[BossHealth]) -> Self {
        let mut bosses: Vec<&BossHealth> = bosses.iter().filter(|boss| boss.max > 0).collect();
        bosses.sort_by_key(|boss| boss.changes.first().map_or(Ticks::MAX, |first| first.0));
        let mut pools: Vec<Pool> = Vec::new();
        for boss in bosses {
            let before = boss.changes.first().and_then(|&(at, hp)| {
                pools
                    .iter_mut()
                    .find(|pool| hp < boss.max && pool.max == boss.max && pool.left(at) == hp)
            });
            match before {
                Some(pool) => {
                    pool.params.push(boss.param);
                    pool.changes.extend(&boss.changes);
                    pool.changes.sort_by_key(|change| change.0);
                }
                None => pools.push(Pool {
                    params: vec![boss.param],
                    max: boss.max,
                    changes: boss.changes.clone(),
                }),
            }
        }
        Self(pools)
    }

    /// How many healths have to be emptied.
    pub fn count(&self) -> usize {
        self.0.len()
    }

    /// The share that is left at a moment, from 0 to 1, or `None` when no
    /// health was seen. `whole` is a fight that got further: its bosses that
    /// didn't come here count as untouched.
    pub fn left(&self, at: Ticks, whole: Option<&Self>) -> Option<f32> {
        let max: i64 = self.0.iter().map(|pool| pool.max).sum();
        let left: i64 = self.0.iter().map(|pool| pool.left(at)).sum();
        if max == 0 {
            return None;
        }
        let (mut same, mut unseen) = (0, 0);
        // Two of the same enemy are two here as well.
        let mut mine: Vec<&Pool> = self.0.iter().collect();
        for pool in whole.iter().flat_map(|whole| &whole.0) {
            let seen = mine
                .iter()
                .position(|mine| mine.params.iter().any(|param| pool.params.contains(param)));
            match seen {
                Some(place) => {
                    mine.swap_remove(place);
                    same += pool.max;
                }
                None => unseen += pool.max,
            }
        }
        // Everyone has more health in New Game Plus, by about the same factor.
        let unseen = if same > 0 {
            unseen as f64 * max as f64 / same as f64
        } else {
            0.
        };
        Some(((left as f64 + unseen) / (max as f64 + unseen)) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boss(param: u32, max: i64, changes: &[(Ticks, i64)]) -> BossHealth {
        BossHealth {
            thing: param,
            param,
            max,
            changes: changes.to_vec(),
        }
    }

    #[test]
    fn a_new_form_goes_on_with_the_health_that_was_left() {
        // Beast Clergyman, then Maliketh.
        let health = Health::new(&[
            boss(1, 1000, &[(10, 1000), (20, 600)]),
            boss(2, 1000, &[(30, 600), (40, 100)]),
        ]);
        assert_eq!(health.count(), 1);
        assert_eq!(health.left(5, None), Some(1.));
        assert_eq!(health.left(35, None), Some(0.6));
        assert_eq!(health.left(40, None), Some(0.1));
    }

    #[test]
    fn two_of_the_same_enemy_each_have_their_own() {
        let health = Health::new(&[
            boss(1, 1000, &[(10, 1000), (20, 0)]),
            boss(1, 1000, &[(10, 1000)]),
        ]);
        assert_eq!(health.count(), 2);
        assert_eq!(health.left(20, None), Some(0.5));
        // Whoever loses before the second one comes has all of it left to do.
        let first = Health::new(&[boss(1, 1000, &[(10, 1000), (20, 500)])]);
        assert_eq!(first.left(20, Some(&health)), Some(0.75));
    }

    #[test]
    fn a_boss_that_was_not_reached_counts_as_untouched() {
        let whole = Health::new(&[
            boss(1, 1000, &[(10, 1000), (20, 0)]),
            boss(2, 3000, &[(30, 3000), (40, 0)]),
        ]);
        // The same bosses in New Game Plus, with twice the health.
        let short = Health::new(&[boss(1, 2000, &[(10, 2000), (20, 1000)])]);
        assert_eq!(short.left(20, None), Some(0.5));
        assert_eq!(short.left(20, Some(&whole)), Some(7. / 8.));
        assert_eq!(whole.left(40, Some(&whole)), Some(0.));
        assert_eq!(Health::default().left(40, Some(&whole)), None);
    }
}
