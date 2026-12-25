//! What a boss's attacks could do to the player, and what they did.
use crate::{
    Ticks,
    contact::PLAYER,
    record::{Event, Timed},
    uses::{Use, attack, during},
};
use std::collections::HashMap;

const SECOND: f32 = 10_000_000.;
/// Stretches in which an attack can hit belong to the same part when they begin
/// this close together, in seconds. One dodge avoids all of them.
const SAME_PART: f32 = 0.4;
/// A projectile hits at most this long after the act that shot it.
const IN_THE_AIR: Ticks = 15 * 10_000_000;
/// A hit can be noted this much before the part that did it, because hits have
/// the time their frame began and animations the time it ended.
const EARLY: Ticks = 500_000;

/// A stretch of an animation in which it can hit, or in which it shoots
/// something that can.
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    /// Seconds into the animation.
    pub from: f32,
    pub until: f32,
    /// What it hits with, in the game's attack parameters.
    pub attacks: Vec<u32>,
}

impl Window {
    /// Seconds into the animation at which its first swing can be seen.
    pub fn pose(&self) -> f32 {
        const SWINGING: f32 = 0.08;
        self.from + SWINGING.min((self.until - self.from) / 2.)
    }
}

/// When every animation of a boss can hit, from the game's files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moves(HashMap<i32, Vec<Window>>);

impl Moves {
    /// `windows` is every animation with all stretches in which it can hit.
    pub fn new(windows: impl IntoIterator<Item = (i32, Vec<Window>)>) -> Self {
        let joined = windows
            .into_iter()
            .map(|(animation, windows)| (animation, join(windows)));
        Self(joined.collect())
    }

    /// The parts of an animation: separate threats, each with something to avoid.
    /// `None` when it isn't in the game's files.
    pub fn parts(&self, animation: i32) -> Option<&[Window]> {
        // Another phase often only has some animations of its own.
        let found = self
            .0
            .get(&animation)
            .or_else(|| self.0.get(&attack(animation)?))?;
        Some(found)
    }
}

fn join(mut windows: Vec<Window>) -> Vec<Window> {
    windows.sort_by(|a, b| a.from.total_cmp(&b.from));
    let mut parts: Vec<Window> = Vec::new();
    let mut last = f32::NEG_INFINITY;
    for window in windows {
        let same = window.from - last <= SAME_PART;
        last = window.from;
        match parts.last_mut() {
            Some(part) if same || window.from <= part.until => {
                part.until = part.until.max(window.until);
                part.attacks.extend(window.attacks);
            }
            _ => parts.push(window),
        }
    }
    parts
}

/// One part of an attack, as it happened in a fight.
#[derive(Clone, Debug, PartialEq)]
pub struct Threat {
    /// Which of the use's attacks it belongs to, and which part of that one.
    pub attack: usize,
    pub part: usize,
    pub from: Ticks,
    pub until: Ticks,
    pub hit: Option<Hit>,
}

/// What one part did to the player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// When it hit first.
    pub at: Ticks,
    /// All of its hits together.
    pub damage: i64,
}

impl Hit {
    fn add(hit: &mut Option<Self>, at: Ticks, damage: i32) {
        hit.get_or_insert(Self { at, damage: 0 }).damage += i64::from(damage);
    }
}

/// What came of one use of an act.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tried {
    /// The parts that came out, in order.
    pub threats: Vec<Threat>,
    /// Hits that none of the parts explains.
    pub other: Option<Hit>,
}

impl Tried {
    pub fn hit(&self) -> bool {
        self.other.is_some() || self.threats.iter().any(|threat| threat.hit.is_some())
    }

    /// Whether anything came out that could have hit the player.
    pub fn could_hit(&self) -> bool {
        self.other.is_some() || !self.threats.is_empty()
    }
}

/// What came of each of `uses`. `moves` has the animations of each boss, by its
/// number in the attempt. Where it has none, every attack is one part.
pub fn tried<'a>(
    events: &[Timed],
    uses: &[Use],
    moves: impl Fn(u32) -> Option<&'a Moves>,
) -> Vec<Tried> {
    let mut tried: Vec<Tried> = uses
        .iter()
        .map(|one| Tried {
            threats: threats(one, moves(one.thing)),
            other: None,
        })
        .collect();
    let attacks = |one: usize, threat: &Threat| -> Option<&'a [u32]> {
        let played = uses[one].attacks().nth(threat.attack)?;
        let parts = moves(uses[one].thing)?.parts(played.id)?;
        Some(&parts[threat.part].attacks)
    };
    for Timed { at, event } in events {
        let Event::Contact(contact) = event else {
            continue;
        };
        let Some(attacker) = contact
            .attacker
            .filter(|who| *who != PLAYER && contact.hits_player())
        else {
            continue;
        };
        let begun = |threat: &&mut Threat| threat.from <= *at + EARLY;
        // The game says which attack it was, so what was shot earlier isn't
        // blamed on what the boss does by now.
        let last = uses.partition_point(|one| one.at <= *at + EARLY);
        let named = (0..last)
            .rev()
            .filter(|&one| uses[one].thing == attacker)
            .take_while(|&one| at.saturating_sub(uses[one].until) <= IN_THE_AIR)
            .find_map(|one| {
                let place = tried[one].threats.iter().rposition(|threat| {
                    threat.from <= *at + EARLY
                        && attacks(one, threat)
                            .is_some_and(|attacks| attacks.contains(&contact.attack))
                })?;
                Some((one, place))
            });
        let hit = match named {
            Some((one, place)) => &mut tried[one].threats[place].hit,
            None => {
                let Some(one) = during(uses, attacker, *at) else {
                    continue;
                };
                let one = &mut tried[one];
                match one.threats.iter_mut().rfind(begun) {
                    Some(threat) => &mut threat.hit,
                    None => &mut one.other,
                }
            }
        };
        Hit::add(hit, *at, contact.damage);
    }
    tried
}

/// The parts of a use that came out before something else began.
fn threats(one: &Use, moves: Option<&Moves>) -> Vec<Threat> {
    let mut threats = Vec::new();
    let mut place = 0;
    for (i, played) in one.animations.iter().enumerate() {
        if attack(played.id).is_none() {
            continue;
        }
        let ends = one.animations.get(i + 1).map_or(one.until, |next| next.at);
        let begins = |seconds: f32| played.at + ((seconds - played.from).max(0.) * SECOND) as Ticks;
        match moves.and_then(|moves| moves.parts(played.id)) {
            Some(parts) => threats.extend(
                parts
                    .iter()
                    .enumerate()
                    .map(|(part, window)| Threat {
                        attack: place,
                        part,
                        from: begins(window.from),
                        until: begins(window.until).min(ends),
                        hit: None,
                    })
                    .take_while(|threat| threat.from < ends),
            ),
            None => threats.push(Threat {
                attack: place,
                part: 0,
                from: played.at,
                until: ends,
                hit: None,
            }),
        }
        place += 1;
    }
    threats
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contact::{Contact, contact};

    const TENTH: Ticks = 1_000_000;

    fn window(from: f32, until: f32, attack: u32) -> Window {
        Window {
            from,
            until,
            attacks: vec![attack],
        }
    }

    /// Two swings of a combo, a quick flurry, and a slow projectile.
    fn moves() -> Moves {
        Moves::new([
            (3000, vec![window(0.9, 1.1, 10)]),
            (3001, vec![window(1., 1.2, 11), window(2., 2.2, 12)]),
            (3002, vec![window(0.1, 0.2, 20)]),
            (3003, vec![]),
        ])
    }

    /// Everyone in these fights is the same boss, and picks act 1 every time.
    fn fight(animations: &[(Ticks, i32)], hits: &[(Ticks, u32)]) -> (Vec<Timed>, Vec<Use>) {
        let mut events = Vec::new();
        for &(at, id) in animations {
            if id < 0 {
                events.push((
                    at,
                    Event::Act {
                        thing: 1,
                        act: 1,
                        distance: 0.,
                        angle: 0.,
                        memory: Vec::new(),
                    },
                ));
                continue;
            }
            events.push((
                at,
                Event::Animation {
                    thing: 1,
                    id,
                    from: 0.,
                    length: 5.,
                    over: false,
                },
            ));
        }
        events.extend(hits.iter().map(|&(at, attack)| {
            let hit = Contact {
                attack,
                ..contact(Some(1), PLAYER, 100)
            };
            (at, Event::Contact(hit))
        }));
        events.sort_by_key(|(at, _)| *at);
        let mut events: Vec<Timed> = events
            .into_iter()
            .map(|(at, event)| Timed {
                at: at * TENTH,
                event,
            })
            .collect();
        events.push(Timed {
            at: 100 * TENTH,
            event: Event::Mark(crate::attempt::Mark::Ended),
        });
        let uses = crate::uses::uses(&events);
        (events, uses)
    }

    /// Which part of which attack hit in each use, with the damage.
    fn hits(tried: &[Tried]) -> Vec<Vec<(usize, usize, i64)>> {
        tried
            .iter()
            .map(|one| {
                one.threats
                    .iter()
                    .filter_map(|threat| Some((threat.attack, threat.part, threat.hit?.damage)))
                    .collect()
            })
            .collect()
    }

    #[test]
    fn swings_in_quick_succession_are_one_part() {
        // Morgott's a003_003029 and a003_003035.
        let flurry = [1.27, 1.5, 1.73, 1.97, 2.33].map(|from| window(from, from + 0.17, 1));
        let combo =
            [0.4, 1.1, 1.37, 1.63, 1.83, 2.5, 2.83].map(|from| window(from, from + 0.15, 1));
        let moves = Moves::new([(3029, flurry.to_vec()), (3035, combo.to_vec())]);
        let starts = |animation| -> Vec<f32> {
            let parts = moves.parts(animation).unwrap();
            parts.iter().map(|part| part.from).collect()
        };
        assert_eq!(starts(3029), [1.27]);
        assert_eq!(starts(3035), [0.4, 1.1, 2.5]);
        // Phase 2 has no windows of its own for it.
        assert_eq!(starts(1_003_029), [1.27]);
    }

    #[test]
    fn only_parts_that_came_out_were_tried() {
        let moves = moves();
        // The second attack is cut off before its second swing by the next one.
        let (events, uses) = fight(&[(0, -1), (0, 3000), (12, 3001), (30, -1), (30, 3003)], &[]);
        let tried = tried(&events, &uses, |_| Some(&moves));
        let threats: Vec<_> = tried[0]
            .threats
            .iter()
            .map(|threat| (threat.attack, threat.part, threat.from / TENTH))
            .collect();
        assert_eq!(threats, [(0, 0, 9), (1, 0, 22)]);
        assert!(!tried[1].could_hit());
    }

    #[test]
    fn a_projectile_belongs_to_the_act_that_shot_it() {
        let moves = moves();
        let (events, uses) = fight(
            &[(0, -1), (0, 3002), (20, -1), (20, 3000)],
            &[(28, 20), (30, 10)],
        );
        let tried = tried(&events, &uses, |_| Some(&moves));
        assert_eq!(hits(&tried), [vec![(0, 0, 100)], vec![(0, 0, 100)]]);
    }

    #[test]
    fn several_hits_of_one_part_are_one_hit_with_all_their_damage() {
        let moves = moves();
        let (events, uses) = fight(&[(0, -1), (0, 3001)], &[(10, 11), (11, 11), (21, 12)]);
        let tried = tried(&events, &uses, |_| Some(&moves));
        assert_eq!(hits(&tried), [[(0, 0, 200), (0, 1, 100)]]);
        assert_eq!(tried[0].threats[0].hit.unwrap().at, 10 * TENTH);
    }

    #[test]
    fn an_attack_that_no_part_has_goes_to_what_was_going_on() {
        let moves = moves();
        let animations = [(0, -1), (0, 3001)];
        let (events, uses) = fight(&animations, &[(5, 99), (15, 99)]);
        let known = tried(&events, &uses, |_| Some(&moves));
        // Before anything of the attack could hit, then after its first swing.
        assert!(known[0].other.is_some());
        assert_eq!(hits(&known), [[(0, 0, 100)]]);
        // Without the game's files the attack is one part from its start.
        let unknown = tried(&events, &uses, |_| None);
        assert_eq!(hits(&unknown), [[(0, 0, 200)]]);
        assert!(unknown[0].other.is_none());
    }
}
