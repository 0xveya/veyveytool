//! The time after an attack in which nothing can hit the player.
use crate::{
    Ticks,
    attacks::{Came, Tried},
    uses::{Next, Use},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opening {
    pub from: Ticks,
    /// When the next attack could hit, or when it was cut short.
    pub until: Ticks,
    /// Whether a stagger, a cutscene or the end of the fight ended it before the
    /// boss did.
    pub cut: bool,
}

impl Opening {
    pub fn length(self) -> Ticks {
        self.until - self.from
    }
}

/// The opening after each use, which is empty when another boss attacked until the next
/// attack of its own. `None` when more of the attack could have followed, and when it isn't known when
/// it can hit.
pub fn openings(uses: &[Use], tried: &[Tried]) -> Vec<Option<Opening>> {
    let threats = || uses.iter().zip(tried).enumerate();
    // When any boss can hit, by when that begins.
    let mut dangers: Vec<(Ticks, Ticks, usize)> = threats()
        .flat_map(|(place, (one, tried))| {
            tried.threats.iter().map(move |threat| {
                let (from, until) = threat.span();
                // What it shot can still land while the boss does something else.
                let lands = from > threat.until;
                let until = if lands { until } else { until.min(one.until) };
                (from, until, place)
            })
        })
        .collect();
    dangers.sort_unstable();
    threats()
        .map(|(place, (one, tried))| {
            let known = |threat: &&crate::attacks::Threat| threat.came != Came::Unknown;
            if tried.cut || tried.threats.is_empty() || !tried.threats.iter().all(|t| known(&t)) {
                return None;
            }
            let own = dangers.iter().filter(|(_, _, other)| *other == place);
            let over = own.map(|(_, until, _)| *until).max()?;
            let mut from = over;
            let mut next = None;
            for &(begins, ends, other) in dangers.iter().filter(|danger| danger.2 != place) {
                if begins > from {
                    next = Some(begins);
                    break;
                }
                if uses[other].thing == one.thing && other > place {
                    // Its next attack can hit before what it shot in this one landed,
                    // unless it is the others who left no time until then.
                    return (begins > over).then_some(Opening {
                        from: begins,
                        until: begins,
                        cut: false,
                    });
                }
                // Another boss is still attacking.
                from = from.max(ends);
            }
            let mut later = uses[place..].iter().filter(|use_| use_.thing == one.thing);
            let end = later.find(|use_| use_.next != Next::Attack);
            let end = end.map_or(Ticks::MAX, |last| last.until);
            let until = next.map_or(end, |next| next.min(end));
            (from < until && until < Ticks::MAX).then_some(Opening {
                from,
                until,
                cut: next.is_none_or(|next| next > end),
            })
        })
        .collect()
}
