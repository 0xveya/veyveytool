//! What the player did at any moment of a fight.
use crate::{
    Ticks,
    contact::PLAYER,
    record::{Event, Timed},
};

/// What someone does, as far as it can be told from their animation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Doing {
    Rolling,
    Backstepping,
    Jumping,
    /// Also during a skill or a spell.
    Attacking,
    /// Without attacking.
    Crouching,
    Guarding,
    UsingItem,
    Sprinting,
    Walking,
    Standing,
    Riding,
    /// Hit, grabbed or on the ground, and unable to do anything.
    Reeling,
}

impl Doing {
    /// Whether it takes a while and then ends by itself, so that when it began
    /// decides what it avoids. Anything else goes on as long as someone likes.
    pub fn is_timed(self) -> bool {
        match self {
            Self::Rolling
            | Self::Backstepping
            | Self::Jumping
            | Self::Attacking
            | Self::UsingItem
            | Self::Reeling => true,
            Self::Crouching
            | Self::Guarding
            | Self::Sprinting
            | Self::Walking
            | Self::Standing
            | Self::Riding => false,
        }
    }

    /// Whether it is there to avoid attacks with.
    pub fn is_dodge(self) -> bool {
        matches!(self, Self::Rolling | Self::Backstepping | Self::Jumping)
    }

    /// What someone did.
    pub fn name(self) -> &'static str {
        match self {
            Self::Rolling => "Rolled",
            Self::Backstepping => "Backstepped",
            Self::Jumping => "Jumped",
            Self::Attacking => "Attacking",
            Self::Crouching => "Ducked",
            Self::Guarding => "Blocking",
            Self::UsingItem => "Using an item",
            Self::Sprinting => "Sprinted",
            Self::Walking => "Walked",
            Self::Standing => "Stood still",
            Self::Riding => "On Torrent",
            Self::Reeling => "Staggered",
        }
    }
}

/// What an animation of the player is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Motion {
    pub doing: Doing,
    /// What players call the attack.
    pub name: Option<&'static str>,
    /// Whether it is the rest of what the animation before it began.
    pub goes_on: bool,
}

/// Something the player did, until the next one begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Did {
    pub at: Ticks,
    pub doing: Doing,
    pub name: Option<&'static str>,
    /// The game's number of the animation that it began with.
    pub animation: i32,
    /// Whether it is an attack that began during the jump before it.
    pub in_air: bool,
}

/// How a row of attacks ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// With this, which avoids attacks.
    Dodge(Doing),
    /// With anything else that the player chose to do.
    Free,
    /// The player was hit, or the fight was over.
    Cut,
}

/// How long what the player shot or cast can still hit after they went on with
/// something else.
const IN_THE_AIR: Ticks = 50_000_000;

/// Attacks of the player, each right after the one before.
#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    /// When the first one began, or the jump that it was done in.
    pub at: Ticks,
    /// When the first and the last attack of them began.
    pub first: Ticks,
    pub last: Ticks,
    /// When something else began.
    pub until: Ticks,
    /// Until when a hit of the player can only come from these attacks.
    pub lands: Ticks,
    pub end: End,
    /// What players call each of them.
    pub moves: Vec<&'static str>,
}

/// Everything the player did in a fight, in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History(Vec<Did>);

impl History {
    /// `motion` says what an animation is, `None` for one that changes nothing.
    pub fn new(events: &[Timed], motion: impl Fn(i32) -> Option<Motion>) -> Self {
        let mut moves: Vec<Did> = Vec::new();
        // What the body does while a guard may be up.
        let mut body = Doing::Standing;
        let mut guarding = false;
        // Whether the arms attack while the legs still jump.
        let mut in_air = false;
        for Timed { at, event } in events {
            let Event::Animation {
                thing: PLAYER,
                id,
                over,
                ..
            } = *event
            else {
                continue;
            };
            let Some(motion) = motion(id) else {
                continue;
            };
            // The arms can guard while the legs walk.
            if over && matches!(motion.doing, Doing::Guarding | Doing::Standing) {
                guarding = motion.doing == Doing::Guarding;
            } else if in_air && motion.doing == Doing::Jumping {
                // The legs go on with the same jump.
                continue;
            } else {
                let jumps = in_air || body == Doing::Jumping;
                in_air = over && jumps && motion.doing == Doing::Attacking;
                body = motion.doing;
                guarding &= !body.is_timed();
            }
            let doing = if guarding { Doing::Guarding } else { body };
            match moves.last_mut() {
                Some(last) if last.doing == doing && !doing.is_timed() => {}
                Some(last) if last.doing == doing && motion.goes_on => {
                    last.name = motion.name.or(last.name);
                }
                _ => moves.push(Did {
                    at: *at,
                    doing,
                    name: motion.name,
                    animation: id,
                    in_air,
                }),
            }
        }
        Self(moves)
    }

    /// All of it.
    pub fn all(&self) -> &[Did] {
        &self.0
    }

    /// What the player did at a moment.
    pub fn at(&self, at: Ticks) -> Option<&Did> {
        let begun = self.0.partition_point(|did| did.at <= at);
        self.0[..begun].last()
    }

    /// Whether the player did something at any moment in between.
    pub fn did(&self, doing: Doing, from: Ticks, until: Ticks) -> bool {
        let begun = self.0.partition_point(|did| did.at <= from);
        let mut during = self.0[begun.saturating_sub(1)..].iter();
        during.any(|did| did.doing == doing && did.at < until)
    }

    /// Whether something that is called `name` began in between.
    pub fn began(&self, name: &str, from: Ticks, until: Ticks) -> bool {
        let earlier = self.0.partition_point(|did| did.at < from);
        let mut during = self.0[earlier..].iter().take_while(|did| did.at < until);
        during.any(|did| did.name == Some(name))
    }

    /// Every row of attacks.
    pub fn chains(&self) -> Vec<Chain> {
        let mut chains = Vec::new();
        let mut open: Option<Chain> = None;
        for (place, did) in self.0.iter().enumerate() {
            if did.doing == Doing::Attacking {
                let jump = || place.checked_sub(1).map(|before| self.0[before].at);
                let chain = open.get_or_insert(Chain {
                    at: did.in_air.then(jump).flatten().unwrap_or(did.at),
                    first: did.at,
                    last: did.at,
                    until: Ticks::MAX,
                    lands: Ticks::MAX,
                    end: End::Cut,
                    moves: Vec::new(),
                });
                chain.last = did.at;
                chain.moves.push(did.name.unwrap_or("Attack"));
            } else if let Some(chain) = open.take() {
                // Items can be thrown.
                let hits = |did: &&Did| matches!(did.doing, Doing::Attacking | Doing::UsingItem);
                let next = self.0[place..].iter().find(hits).map(|next| next.at);
                let lands = did.at + IN_THE_AIR;
                chains.push(Chain {
                    until: did.at,
                    lands: next.map_or(lands, |next| next.min(lands)),
                    end: match did.doing {
                        dodge if dodge.is_dodge() => End::Dodge(dodge),
                        Doing::Reeling => End::Cut,
                        _ => End::Free,
                    },
                    ..chain
                });
            }
        }
        chains.extend(open);
        chains
    }

    /// What answered something that came at `at`: what was going on, or the dodge that
    /// the player began until `until` if they weren't busy.
    pub fn answer(&self, at: Ticks, until: Ticks) -> Option<&Did> {
        let begun = self.0.partition_point(|did| did.at <= at);
        let now = self.0[..begun].last();
        if now.is_some_and(|did| did.doing.is_timed()) {
            return now;
        }
        let late = self.0[begun..].iter().take_while(|did| did.at <= until);
        // Being hit isn't an answer.
        let mut late = late.take_while(|did| did.doing != Doing::Reeling);
        late.find(|did| did.doing.is_dodge()).or(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made-up numbers for what this needs to tell apart.
    fn motion(id: i32) -> Option<Motion> {
        let (doing, name, goes_on) = match id {
            1 => (Doing::Walking, None, false),
            2 => (Doing::Rolling, None, false),
            3 => (Doing::Attacking, Some("Charged R2"), false),
            4 => (Doing::Attacking, Some("R2"), true),
            5 => (Doing::Guarding, None, false),
            6 => (Doing::Standing, None, false),
            7 => (Doing::Reeling, None, false),
            8 => (Doing::Jumping, None, false),
            9 => (Doing::Attacking, Some("Jumping R2"), false),
            10 => (Doing::Attacking, Some("Jumping R2"), true),
            _ => return None,
        };
        Some(Motion {
            doing,
            name,
            goes_on,
        })
    }

    /// `over` for animations that only move the arms.
    fn moves(animations: &[(Ticks, i32, bool)]) -> History {
        let events: Vec<Timed> = animations
            .iter()
            .map(|&(at, id, over)| Timed {
                at,
                event: Event::Animation {
                    thing: PLAYER,
                    id,
                    from: 0.,
                    length: 1.,
                    over,
                },
            })
            .collect();
        History::new(&events, motion)
    }

    fn list(moves: &History) -> Vec<(Ticks, Doing, Option<&str>)> {
        let did = moves.0.iter();
        did.map(|did| (did.at, did.doing, did.name)).collect()
    }

    #[test]
    fn a_move_lasts_until_another_one_begins() {
        // Walking plays one step after another, and a released attack goes on
        // with its end.
        let moves = moves(&[
            (0, 1, false),
            (7, 1, false),
            (10, 99, false),
            (20, 3, false),
            (25, 4, false),
            (30, 3, false),
            (40, 2, false),
            (50, 2, false),
        ]);
        assert_eq!(
            list(&moves),
            [
                (0, Doing::Walking, None),
                (20, Doing::Attacking, Some("R2")),
                (30, Doing::Attacking, Some("Charged R2")),
                (40, Doing::Rolling, None),
                (50, Doing::Rolling, None),
            ]
        );
    }

    #[test]
    fn a_guard_stays_up_while_walking_until_it_is_lowered_or_dropped() {
        let moves = moves(&[
            (0, 1, false),
            (5, 5, true),
            (10, 1, false),
            (15, 6, true),
            (20, 5, true),
            (25, 2, false),
            (30, 1, false),
        ]);
        assert_eq!(
            list(&moves),
            [
                (0, Doing::Walking, None),
                (5, Doing::Guarding, None),
                (15, Doing::Walking, None),
                (20, Doing::Guarding, None),
                (25, Doing::Rolling, None),
                (30, Doing::Walking, None),
            ]
        );
    }

    #[test]
    fn a_jumping_attack_lasts_from_the_jump_until_after_the_landing() {
        let history = moves(&[
            (0, 1, false),
            (10, 8, false),
            // The legs go on with the jump while the arms attack.
            (13, 9, true),
            (15, 8, false),
            (18, 10, false),
            (25, 1, false),
        ]);
        let chain = |chain: &Chain| (chain.at, chain.first, chain.last, chain.until);
        let chains = history.chains();
        assert_eq!(
            chains.iter().map(chain).collect::<Vec<_>>(),
            [(10, 13, 13, 25)]
        );
        assert_eq!(chains[0].moves, ["Jumping R2"]);
        // An attack after the landing doesn't need the jump, and the next jump is
        // one of its own.
        let history = moves(&[(10, 8, false), (15, 4, false), (20, 8, false)]);
        let chains = history.chains();
        assert_eq!(
            chains.iter().map(chain).collect::<Vec<_>>(),
            [(15, 15, 15, 20)]
        );
        assert_eq!(chains[0].end, End::Dodge(Doing::Jumping));
    }

    #[test]
    fn a_dodge_can_come_a_little_late() {
        let moves = moves(&[
            (0, 1, false),
            (10, 2, false),
            (20, 1, false),
            (30, 7, false),
        ]);
        let answer = |at, until| moves.answer(at, until).map(|did| (did.at, did.doing));
        assert_eq!(answer(5, 8), Some((0, Doing::Walking)));
        assert_eq!(answer(5, 12), Some((10, Doing::Rolling)));
        assert_eq!(answer(15, 25), Some((10, Doing::Rolling)));
        // What hit them came after what they did about it.
        assert_eq!(answer(25, 35), Some((20, Doing::Walking)));
        // Walking is what avoided it, an attack that they began later didn't.
        let moves = self::moves(&[(0, 1, false), (10, 3, false)]);
        assert_eq!(moves.answer(5, 12).map(|did| did.at), Some(0));
    }
}
