//! What it does now and then: moves that take over when one thing is
//! different, such as you lying on the ground or it having attacked for a
//! while. Found by trying every open question and counting its memory up.
use super::survey::{places, spots};
use crate::{Fight, Odds, Situation, Step};
use serde::Serialize;
use std::collections::BTreeMap;

/// What has to be so.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Cause {
    /// A question (as in [`Situation::flags`]) with this answer.
    Answer(String, bool),
    /// AI memory at this value or above.
    AtLeast {
        slot: i64,
        value: u8,
        /// It counts its own moves there.
        counts: bool,
    },
    /// AI memory at exactly this value.
    Is { slot: i64, value: u8 },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Special {
    pub cause: Cause,
    /// Other causes that do the same.
    pub or: Vec<Cause>,
    /// The moves that take over, and how likely they are at most.
    pub acts: Vec<(u32, f64)>,
}

/// It takes over with this chance, where it has less than the other one
/// usually.
const TAKES_OVER: f64 = 0.6;
const USUALLY: f64 = 0.35;
/// Memory is counted up to here.
const MOST: u8 = 10;
/// A cause that changes everything is another fight, not a special case.
const MAX_ACTS: usize = 3;

/// The acts something makes take over, with their highest chance.
type Acts = BTreeMap<u32, f64>;

impl Cause {
    pub fn label(&self) -> String {
        match self {
            Self::Answer(question, yes) => {
                let text = crate::human::question(question);
                match (
                    yes,
                    text.strip_suffix(" has run out"),
                    text.split_once(" ≥ "),
                ) {
                    (true, ..) => format!("When {text}"),
                    (false, Some(timer), _) => format!("While {timer} runs"),
                    (false, _, Some((time, least)))
                        if text.starts_with("the time since attack ") =>
                    {
                        let attack = time.trim_start_matches("the time since attack ");
                        format!("Less than {least} s after a{attack}")
                    }
                    (false, ..) => format!("When {}", crate::human::negated(&text)),
                }
            }
            Self::AtLeast {
                value,
                counts: true,
                ..
            } => format!("After {value} moves"),
            Self::AtLeast { slot, value, .. } => format!("When #{slot} ≥ {value}"),
            Self::Is { slot, value } => format!("When #{slot} = {value}"),
        }
    }

    /// `sit` where this is so.
    pub fn apply(&self, sit: &mut Situation) {
        match self {
            Self::Answer(question, yes) => {
                sit.flags.insert(question.clone(), *yes);
            }
            Self::AtLeast { slot, value, .. } | Self::Is { slot, value } => {
                sit.numbers.insert(*slot, (*value).into());
            }
        }
    }
}

fn take_over(usual: &Odds, now: &Odds, found: &mut Acts) {
    for act in now.acts.iter().filter(|act| act.chance >= TAKES_OVER) {
        let before = usual.acts.iter().find(|usual| usual.act == act.act);
        if before.map_or(0., |before| before.chance) <= USUALLY {
            let most = found.entry(act.act).or_default();
            *most = most.max(act.chance);
        }
    }
}

impl Fight {
    pub(super) fn specials(
        &self,
        questions: &BTreeMap<String, bool>,
        situations: &[Vec<Situation>],
    ) -> Vec<Special> {
        let spots: Vec<(Situation, Odds)> = places(situations)
            .flat_map(|(_, sit)| spots(sit).collect::<Vec<_>>())
            .map(|spot| {
                let odds = self.odds(&spot);
                (spot, odds)
            })
            .collect();
        let with = |cause: &Cause| {
            let mut found = Acts::new();
            for (spot, usual) in &spots {
                let mut now = spot.clone();
                cause.apply(&mut now);
                take_over(usual, &self.odds(&now), &mut found);
            }
            found
        };
        let mut out: Vec<(Cause, Acts)> = (questions.iter())
            .map(|(question, assumed)| Cause::Answer(question.clone(), !assumed))
            .map(|cause| {
                let acts = with(&cause);
                (cause, acts)
            })
            .collect();
        for slot in self.memory_reads() {
            let counts = spots
                .first()
                .is_some_and(|(spot, _)| self.counts(slot, spot));
            let found: Vec<Acts> = (1..=MOST)
                .map(|value| with(&Cause::Is { slot, value }))
                .collect();
            // Where each act starts to take over, and whether it goes on.
            let mut starts: BTreeMap<Cause, Acts> = BTreeMap::new();
            for (value, acts) in (1..=MOST).zip(&found) {
                let index = usize::from(value) - 1;
                let before = index.checked_sub(1).map(|before| &found[before]);
                for (act, chance) in acts {
                    if before.is_some_and(|before| before.contains_key(act)) {
                        continue;
                    }
                    let goes_on = found
                        .get(index + 1)
                        .is_none_or(|next| next.contains_key(act));
                    let cause = if goes_on {
                        Cause::AtLeast {
                            slot,
                            value,
                            counts,
                        }
                    } else {
                        Cause::Is { slot, value }
                    };
                    starts.entry(cause).or_default().insert(*act, *chance);
                }
            }
            out.extend(starts);
        }
        let mut specials: Vec<Special> = Vec::new();
        for (cause, acts) in out {
            if !(1..=MAX_ACTS).contains(&acts.len()) {
                continue;
            }
            let mut acts: Vec<(u32, f64)> = acts.into_iter().collect();
            acts.sort_by(|a, b| b.1.total_cmp(&a.1));
            let same = |other: &&mut Special| {
                matches!(
                    (&other.cause, &cause),
                    (Cause::Answer(..), Cause::Answer(..))
                ) && other
                    .acts
                    .iter()
                    .map(|(act, _)| act)
                    .eq(acts.iter().map(|(act, _)| act))
            };
            match specials.iter_mut().find(same) {
                Some(other) => other.or.push(cause),
                None => specials.push(Special {
                    cause,
                    or: Vec::new(),
                    acts,
                }),
            }
        }
        // What only a player's own state decides comes first, then what it
        // counts, then its inner workings.
        specials.sort_by_key(|special| match &special.cause {
            Cause::Answer(question, _) if question.contains("TARGET_ENE") => 0,
            Cause::AtLeast { counts: true, .. } => 1,
            _ => 2,
        });
        specials
    }

    /// Whether picking an act adds one to this memory, whatever it is.
    fn counts(&self, slot: i64, spot: &Situation) -> bool {
        [0., 3.].into_iter().all(|before| {
            let mut sit = spot.clone();
            sit.numbers.insert(slot, before);
            let run = self.run_activate(&sit);
            let mut steps = run.paths.iter().flat_map(|path| &path.steps);
            steps.any(|step| {
                matches!(step, Step::SetFlag { index, value }
                    if *index == slot && *value == before + 1.)
            })
        })
    }
}

#[cfg(test)]
mod tests;
