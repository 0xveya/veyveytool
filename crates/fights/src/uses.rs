//! What a boss did in a fight, one use of an act after the other.
use crate::{
    Ticks,
    attempt::Mark,
    contact::PLAYER,
    record::{Event, Timed},
};

/// The same attack in another phase differs by this in its number.
const PHASE: i32 = 1_000_000;
const FIRST_LINK: i32 = 20_000;

/// The number of an attack animation without the phase it belongs to, `None` for
/// anything else, such as walking or hopping.
///
/// Some of those from 20000 on only link two attacks. Which ones is up to the game's
/// files, see [`Moves::is_link`](crate::attacks::Moves::is_link).
pub fn attack(animation: i32) -> Option<i32> {
    let number = animation.rem_euclid(PHASE);
    (animation >= 0 && matches!(number, 3000..4000 | FIRST_LINK..21_000)).then_some(number)
}

/// Whether an attack is one of those that can be there only to link two others.
pub fn can_be_link(animation: i32) -> bool {
    attack(animation).is_some_and(|number| number >= FIRST_LINK)
}

/// An animation that was played as part of a use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Played {
    pub at: Ticks,
    pub id: i32,
    /// Seconds into it when it was seen first.
    pub from: f32,
    /// Seconds, when nothing cuts it short.
    pub length: f32,
}

/// What began when a use was over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// An attack of the next act.
    Attack,
    /// The boss was staggered and couldn't do anything.
    Stagger,
    Cutscene,
    /// The boss was beaten, or the fight was over.
    Nothing,
}

/// One act from its first attack until the boss does something else.
#[derive(Clone, Debug, PartialEq)]
pub struct Use {
    /// Who does it.
    pub thing: u32,
    pub act: u8,
    /// When the boss picked it.
    pub picked: Ticks,
    /// When its first attack began.
    pub at: Ticks,
    /// When `next` began.
    pub until: Ticks,
    pub next: Next,
    /// Whether an attack was cut short by something other than the next one, so
    /// more could have followed.
    pub interrupted: bool,
    /// Between the player and the boss when the act was picked, in metres.
    pub distance: f32,
    /// Where the player was then, in radians from where the boss faced.
    pub angle: f32,
    /// Its attacks and what came between them, in order.
    pub animations: Vec<Played>,
}

impl Use {
    /// Its attacks, with those that may only link others.
    pub fn attacks(&self) -> impl Iterator<Item = &Played> {
        self.animations
            .iter()
            .filter(|played| attack(played.id).is_some())
    }

    fn close(&mut self, at: Ticks, next: Next) {
        self.until = at;
        self.next = next;
        self.interrupted = next != Next::Attack
            && self.animations.last().is_some_and(|last| {
                let seen = at.saturating_sub(last.at) as f32 / SECOND;
                attack(last.id).is_some() && last.from + seen < last.length - A_FRAME
            });
    }
}

const SECOND: f32 = 10_000_000.;
/// An animation that ends in the frame in which something else begins wasn't cut
/// short. In seconds, with some room for slow frames.
const A_FRAME: f32 = 0.05;

/// Which of `uses` a boss was in at a moment.
pub fn during(uses: &[Use], thing: u32, at: Ticks) -> Option<usize> {
    let begun = uses.partition_point(|one| one.at <= at);
    let last = uses[..begun].iter().rposition(|one| one.thing == thing)?;
    (at <= uses[last].until).then_some(last)
}

/// Animations in which a boss can't go on: stance breaks, critical hits and
/// getting up from them.
pub(crate) fn is_helpless(animation: i32) -> bool {
    matches!(animation.rem_euclid(PHASE), 8000..9000 | 11000..12000)
}

/// Every use in a fight, in order.
///
/// The boss picks acts again and again until one can start, and walks up to the
/// player for some. So a use begins with the first attack after a pick, and
/// belongs to the last act that was picked before it.
pub fn uses(events: &[Timed]) -> Vec<Use> {
    struct Boss {
        thing: u32,
        /// The last pick that no attack followed yet.
        picked: Option<(Ticks, u8, f32, f32)>,
        /// Where its unfinished use is in the list.
        open: Option<usize>,
    }
    fn boss(bosses: &mut Vec<Boss>, thing: u32) -> &mut Boss {
        let place = bosses
            .iter()
            .position(|boss| boss.thing == thing)
            .unwrap_or_else(|| {
                bosses.push(Boss {
                    thing,
                    picked: None,
                    open: None,
                });
                bosses.len() - 1
            });
        &mut bosses[place]
    }
    let mut uses: Vec<Use> = Vec::new();
    let mut bosses: Vec<Boss> = Vec::new();
    let close = |uses: &mut Vec<Use>, open: Option<usize>, at: Ticks, next: Next| {
        if let Some(open) = open {
            uses[open].close(at, next);
        }
    };
    // When the fight was over, unless another phase followed.
    let mut over: Option<Ticks> = None;
    for Timed { at, event } in events {
        if let Some(ended) = over {
            if *event == Event::Mark(Mark::Began) {
                for boss in &mut bosses {
                    close(&mut uses, boss.open.take(), ended, Next::Cutscene);
                }
                over = None;
            }
            continue;
        }
        match *event {
            Event::Act {
                thing,
                act,
                distance,
                angle,
                ..
            } => boss(&mut bosses, thing).picked = Some((*at, act, distance, angle)),
            Event::Animation {
                thing,
                id,
                from,
                length,
                over,
                // A flinch plays over what the boss does, an attack never does.
            } if thing != PLAYER && (!over || attack(id).is_some()) => {
                let boss = boss(&mut bosses, thing);
                let played = Played {
                    at: *at,
                    id,
                    from,
                    length,
                };
                if is_helpless(id) {
                    close(&mut uses, boss.open.take(), *at, Next::Stagger);
                    continue;
                }
                if attack(id).is_some()
                    && let Some((picked, act, distance, angle)) = boss.picked.take()
                {
                    close(&mut uses, boss.open.take(), *at, Next::Attack);
                    boss.open = Some(uses.len());
                    uses.push(Use {
                        thing,
                        act,
                        picked,
                        at: *at,
                        until: *at,
                        next: Next::Nothing,
                        interrupted: false,
                        distance,
                        angle,
                        animations: Vec::new(),
                    });
                }
                if let Some(open) = boss.open {
                    uses[open].animations.push(played);
                }
            }
            Event::Mark(Mark::Down { thing, down: true }) => {
                let open = boss(&mut bosses, thing).open.take();
                close(&mut uses, open, *at, Next::Nothing);
            }
            Event::Mark(Mark::Cutscene { on: true }) => {
                for boss in &mut bosses {
                    close(&mut uses, boss.open.take(), *at, Next::Cutscene);
                }
            }
            // What a boss does afterwards isn't aimed at anyone.
            Event::Mark(Mark::PlayerDied | Mark::PlayerLeft | Mark::Interrupted | Mark::Ended) => {
                over = Some(*at);
            }
            _ => {}
        }
    }
    let end = over.or(events.last().map(|last| last.at)).unwrap_or(0);
    for boss in bosses {
        close(&mut uses, boss.open, end, Next::Nothing);
    }
    for one in &mut uses {
        // Walking or standing after the last attack isn't part of it.
        while one
            .animations
            .last()
            .is_some_and(|last| attack(last.id).is_none())
        {
            one.animations.pop();
        }
    }
    uses
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(list: Vec<(Ticks, Event)>) -> Vec<Timed> {
        list.into_iter()
            .map(|(at, event)| Timed { at, event })
            .collect()
    }

    fn pick(act: u8) -> Event {
        Event::Act {
            thing: 1,
            act,
            distance: f32::from(act),
            angle: 0.,
            memory: Vec::new(),
        }
    }

    fn plays(id: i32) -> Event {
        Event::Animation {
            thing: 1,
            id,
            from: 0.,
            // Far longer than these events are apart.
            length: 3.,
            over: false,
        }
    }

    #[test]
    fn a_use_belongs_to_the_last_pick_before_its_first_attack() {
        let events = events(vec![
            // Picked again and again while the act can't start yet.
            (0, pick(7)),
            (1, pick(20)),
            (2, plays(2000)),
            (3, plays(3028)),
            (4, plays(1_020_006)),
            (5, plays(1_003_004)),
            (6, plays(0)),
            // The same act right away again.
            (7, pick(20)),
            (8, plays(3028)),
            (9, plays(8700)),
            (10, plays(3011)),
            (11, pick(1)),
            (12, plays(3000)),
            (13, Event::Mark(Mark::PlayerDied)),
        ]);
        let uses = uses(&events);
        let seen: Vec<_> = uses
            .iter()
            .map(|one| {
                let ids: Vec<i32> = one.animations.iter().map(|played| played.id).collect();
                (one.act, one.at, one.until, one.next, one.interrupted, ids)
            })
            .collect();
        assert_eq!(
            seen,
            [
                (
                    20,
                    3,
                    8,
                    Next::Attack,
                    false,
                    vec![3028, 1_020_006, 1_003_004]
                ),
                // Without a pick, the attack after a stance break is nobody's.
                (20, 8, 9, Next::Stagger, true, vec![3028]),
                (1, 12, 13, Next::Nothing, true, vec![3000]),
            ]
        );
        assert_eq!(uses[0].attacks().count(), 3);
        assert_eq!(during(&uses, 1, 4), Some(0));
        assert_eq!(during(&uses, 1, 13), Some(2), "the hit that ended it");
        assert_eq!(during(&uses, 1, 11), None);
        assert_eq!(during(&uses, 2, 4), None);
    }

    #[test]
    fn only_an_attack_that_goes_on_can_be_cut_short() {
        const SECOND: Ticks = 10_000_000;
        let ends = |events: Vec<(Ticks, Event)>| {
            let uses = uses(&self::events(events));
            uses.iter().map(|one| one.interrupted).collect::<Vec<_>>()
        };
        let staggered = (4 * SECOND, plays(8700));
        // The boss walks when its stance breaks.
        let walks = (2 * SECOND, plays(2000));
        assert_eq!(
            ends(vec![
                (0, pick(1)),
                (1, plays(3000)),
                walks,
                staggered.clone()
            ]),
            [false]
        );
        // The attack is three seconds long.
        assert_eq!(
            ends(vec![(0, pick(1)), (1, plays(3000)), staggered.clone()]),
            [false]
        );
        let late = (2 * SECOND, plays(3000));
        assert_eq!(ends(vec![(0, pick(1)), late, staggered]), [true]);
    }

    #[test]
    fn a_boss_that_falls_does_not_end_what_the_other_one_does() {
        let of = |thing, event: Event| match event {
            Event::Act {
                act,
                distance,
                angle,
                memory,
                ..
            } => Event::Act {
                thing,
                act,
                distance,
                angle,
                memory,
            },
            Event::Animation {
                id,
                from,
                length,
                over,
                ..
            } => Event::Animation {
                thing,
                id,
                from,
                length,
                over,
            },
            other => other,
        };
        let down = Mark::Down {
            thing: 1,
            down: true,
        };
        let uses = uses(&events(vec![
            (0, of(1, pick(1))),
            (0, of(2, pick(2))),
            (1, of(1, plays(3000))),
            (1, of(2, plays(3001))),
            (2, Event::Mark(down)),
            (5, Event::Mark(Mark::PlayerDied)),
        ]));
        let until: Vec<_> = uses.iter().map(|one| (one.thing, one.until)).collect();
        assert_eq!(until, [(1, 2), (2, 5)]);
    }

    #[test]
    fn a_new_phase_goes_on_after_the_fight_stopped() {
        let uses = uses(&events(vec![
            (0, Event::Mark(Mark::Began)),
            (1, pick(1)),
            (1, plays(3000)),
            (5, Event::Mark(Mark::Ended)),
            (6, plays(3001)),
            (9, Event::Mark(Mark::Began)),
            (10, pick(2)),
            (10, plays(3002)),
            (12, Event::Mark(Mark::PlayerDied)),
        ]));
        let seen: Vec<_> = uses.iter().map(|one| (one.act, one.until)).collect();
        assert_eq!(seen, [(1, 5), (2, 12)]);
    }
}
