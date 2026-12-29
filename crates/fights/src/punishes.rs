//! What the player did to a boss during and after its attacks.
use crate::{
    Ticks,
    attacks::Tried,
    contact::PLAYER,
    openings::Opening,
    player::{Chain, History},
    record::{Event, Timed},
    track::Track,
    uses::{Next, Use},
};

/// Stance is only noted every tenth of a second or so.
const NOTED: Ticks = 2_000_000;

/// When a punish was, next to the parts of the attack. Here a part is its place in
/// [`Tried::threats`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Place<Part = usize> {
    /// Over before this part came, which was the next one.
    Before(Part),
    /// While these parts could hit, from the first to the last that came.
    During(Part, Part),
    After,
}

impl<Part> Place<Part> {
    /// The same with other names for the parts.
    pub fn map<Other>(self, name: impl Fn(Part) -> Other) -> Place<Other> {
        match self {
            Self::Before(part) => Place::Before(name(part)),
            Self::During(first, last) => Place::During(name(first), name(last)),
            Self::After => Place::After,
        }
    }
}

/// One or more attacks of the player in a row, against an attack of a boss.
#[derive(Clone, Debug, PartialEq)]
pub struct Punish {
    pub chain: Chain,
    pub place: Place,
    /// How often it hit the boss, and what all of it did.
    pub hits: usize,
    pub damage: i64,
    /// What it took from the stance of the boss.
    pub stance: f32,
    /// When it last hit.
    pub last_hit: Option<Ticks>,
    /// Whether the player was hit meanwhile.
    pub was_hit: bool,
    /// Between the player and the boss when it began, in metres.
    pub distance: Option<f32>,
}

/// What there is to know about a fight to find punishes in it.
#[derive(Clone, Copy, Debug)]
pub struct Fight<'a> {
    pub events: &'a [Timed],
    pub uses: &'a [Use],
    pub player: &'a History,
    pub distances: &'a Track,
    pub stance: &'a Track,
}

/// The punishes of each use, in order. What the player does while the boss already
/// winds up for its next attack is in the opening of the last one as well as before
/// the first part of the next one, so it is a punish of both.
pub fn punishes(fight: Fight, tried: &[Tried], openings: &[Option<Opening>]) -> Vec<Vec<Punish>> {
    let mut found: Vec<Vec<Punish>> = vec![Vec::new(); fight.uses.len()];
    for chain in fight.player.chains() {
        let from = fight.events.partition_point(|timed| timed.at < chain.at);
        let contacts = |until: Ticks| {
            let events = fight.events[from..].iter();
            events
                .take_while(move |timed| timed.at <= until)
                .filter_map(|timed| match &timed.event {
                    Event::Contact(contact) => Some((timed.at, contact)),
                    _ => None,
                })
        };
        let landed = || {
            contacts(chain.lands).filter(|(at, contact)| {
                // What was shot before can still land during the jump.
                *at >= chain.first
                    && contact.attacker == Some(PLAYER)
                    && contact.victim != PLAYER
                    && contact.damage > 0
            })
        };
        let begun = fight.uses.partition_point(|one| one.at <= chain.at);
        let open = |place: &usize| {
            let one = &fight.uses[*place];
            // Whatever is done to a staggered boss doesn't answer an attack.
            let opening = openings[*place].filter(|_| one.next == Next::Attack);
            chain.at < opening.map_or(one.until, |opening| opening.until.max(one.until))
        };
        let candidates = || (0..begun).rev().filter(open);
        // Who was hit. A miss was meant for whoever attacked last.
        let aimed = if landed().next().is_some() {
            candidates()
                .map(|place| fight.uses[place].thing)
                .find(|thing| landed().any(|(_, contact)| contact.victim == *thing))
        } else {
            candidates().next().map(|place| fight.uses[place].thing)
        };
        let Some(thing) = aimed else {
            continue;
        };
        let landed = || landed().filter(|(_, contact)| contact.victim == thing);
        let last_hit = landed().map(|(at, _)| at).last();
        let punish = |place: usize| Punish {
            place: placed(&chain, &tried[place]),
            hits: landed().count(),
            damage: landed().map(|(_, hit)| i64::from(hit.damage)).sum(),
            stance: match last_hit {
                Some(last) => fight.stance.lost(thing, chain.first, last + NOTED),
                None => 0.,
            },
            last_hit,
            was_hit: contacts(chain.until).any(|(_, contact)| contact.hits_player()),
            distance: fight.distances.at(thing, chain.at),
            chain: chain.clone(),
        };
        for place in candidates().filter(|place| fight.uses[*place].thing == thing) {
            found[place].push(punish(place));
        }
    }
    found
}

fn placed(chain: &Chain, tried: &Tried) -> Place {
    // Something that was shot can land after the parts that came out later.
    let came = |part: &usize| tried.threats[*part].span().0;
    let parts = || 0..tried.threats.len();
    let during = || {
        parts().filter(|part| {
            let (from, until) = tried.threats[*part].span();
            from < chain.until && until > chain.at
        })
    };
    if let (Some(first), Some(last)) = (during().min_by_key(came), during().max_by_key(came)) {
        return Place::During(first, last);
    }
    let later = parts().filter(|part| came(part) >= chain.until);
    later.min_by_key(came).map_or(Place::After, Place::Before)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        attacks::{self, Moves, Window},
        contact::{Contact, contact},
        openings::{after, between, stance_breaks, through},
        player::{Doing, End, Motion},
        record::Value,
    };

    const TENTH: Ticks = 1_000_000;
    const BOSS: u32 = 1;
    const OTHER: u32 = 2;

    fn motion(id: i32) -> Option<Motion> {
        let (doing, name) = match id {
            1 => (Doing::Walking, None),
            2 => (Doing::Rolling, None),
            3 => (Doing::Attacking, Some("R1")),
            4 => (Doing::Attacking, Some("R2")),
            5 => (Doing::Reeling, None),
            _ => return None,
        };
        Some(Motion {
            doing,
            name,
            goes_on: false,
        })
    }

    /// What happens in a fight, in tenths of a second.
    enum Does {
        Plays(u32, i32),
        Hits(u32, u32),
        /// What this boss shot hits the player.
        Lands(u32),
        Stance(i64),
    }
    use Does::{Hits, Lands, Plays, Stance};

    /// Attack 3000 of a boss can hit after 1 and after 2 seconds, for 0.2 s. Attack
    /// 3001 shoots something after 0.5 s and can hit after 1 second. Attack 3002 can
    /// hit from 1 to 3 seconds.
    fn fight(list: &[(Ticks, Does)]) -> (Vec<Option<Opening>>, Vec<Vec<Punish>>) {
        let found = found(list);
        (found.after, found.punishes)
    }

    struct Found {
        after: Vec<Option<Opening>>,
        between: Vec<Vec<(usize, usize, Opening)>>,
        stance_breaks: Vec<Vec<Opening>>,
        punishes: Vec<Vec<Punish>>,
        /// For each punish.
        through: Vec<Vec<Option<(usize, usize, Opening)>>>,
    }

    fn found(list: &[(Ticks, Does)]) -> Found {
        let mut events = Vec::new();
        for (at, does) in list {
            let event = match *does {
                Plays(thing, id) => {
                    if matches!(id, 3000..=3002) {
                        events.push(Timed {
                            at: at * TENTH,
                            event: Event::Act {
                                thing,
                                act: 1,
                                distance: 0.,
                                angle: 0.,
                                memory: Vec::new(),
                            },
                        });
                    }
                    Event::Animation {
                        thing,
                        id,
                        from: 0.,
                        length: 4.,
                        over: false,
                    }
                }
                Hits(from, to) => Event::Contact(Contact {
                    ..contact(Some(from), to, 100)
                }),
                Lands(from) => Event::Contact(Contact {
                    attack: 2,
                    ..contact(Some(from), PLAYER, 100)
                }),
                Stance(now) => Event::Changed {
                    thing: BOSS,
                    value: Value::Stance,
                    detail: 0,
                    now: now * 100,
                },
            };
            events.push(Timed {
                at: at * TENTH,
                event,
            });
        }
        events.push(Timed {
            at: 200 * TENTH,
            event: Event::Mark(crate::attempt::Mark::Ended),
        });
        let window = |from: f32, attack| Window {
            from,
            until: from + 0.2,
            attacks: vec![attack],
            reach: Vec::new(),
            is_melee: true,
        };
        let shot = Window {
            is_melee: false,
            ..window(0.5, 2)
        };
        let flames = Window {
            until: 3.,
            ..window(1., 3)
        };
        let moves = Moves::new([
            (3000, vec![window(1., 1), window(2., 1)]),
            (3001, vec![shot, window(1., 1)]),
            (3002, vec![flames]),
        ]);
        let uses = crate::uses::uses(&events);
        let player = History::new(&events, motion);
        let distances = Track::default();
        let tried = attacks::tried(
            attacks::Fight {
                events: &events,
                uses: &uses,
                player: &player,
                distances: &distances,
                strokes: &[],
            },
            |_| Some(&moves),
        );
        let after = after(&uses, &tried, &player);
        let stance = Track::new(&events, Value::Stance);
        let fight = Fight {
            events: &events,
            uses: &uses,
            player: &player,
            distances: &distances,
            stance: &stance,
        };
        let punishes = punishes(fight, &tried, &after);
        let through = punishes.iter().enumerate().map(|(place, punishes)| {
            let through = |one| through(one, &tried[place], after[place]);
            punishes.iter().map(through).collect()
        });
        Found {
            between: between(&uses, &tried, &player),
            stance_breaks: stance_breaks(&uses, &events, &player),
            through: through.collect(),
            after,
            punishes,
        }
    }

    fn spans(openings: &[Option<Opening>]) -> Vec<Option<(Ticks, Ticks, bool)>> {
        let span = |one: Opening| (one.from / TENTH, one.until / TENTH, one.cut);
        openings.iter().map(|one| one.map(span)).collect()
    }

    #[test]
    fn an_opening_lasts_until_anyone_can_hit_again() {
        let (openings, _) = fight(&[
            (0, Plays(BOSS, 3000)),
            (40, Plays(BOSS, 3000)),
            // Another boss is 0.1 s behind, so it can still hit after this one.
            (41, Plays(OTHER, 3000)),
            // Staggered before the second part of this one came out.
            (100, Plays(BOSS, 3000)),
            (115, Plays(BOSS, 8000)),
            // And here in the opening.
            (140, Plays(BOSS, 3000)),
            (170, Plays(BOSS, 8000)),
        ]);
        assert_eq!(
            spans(&openings),
            [
                Some((22, 50, false)),
                Some((63, 110, false)),
                Some((63, 110, false)),
                None,
                Some((162, 170, true)),
            ]
        );
    }

    #[test]
    fn what_a_boss_shot_is_dangerous_when_it_lands() {
        let shot = |next, lands| {
            fight(&[
                (0, Plays(BOSS, 3001)),
                // Between the shot and the swing, and between the swing and where
                // it lands.
                (6, Plays(PLAYER, 3)),
                (8, Plays(PLAYER, 1)),
                (13, Plays(PLAYER, 3)),
                (17, Plays(PLAYER, 1)),
                (next, Plays(BOSS, 3000)),
                (lands, Lands(BOSS)),
            ])
        };
        let (openings, punishes) = shot(20, 25);
        assert_eq!(spans(&openings)[0], Some((26, 30, false)));
        let places: Vec<_> = punishes[0].iter().map(|one| one.place).collect();
        assert_eq!(places, [Place::Before(1), Place::Before(0)]);
        // The next attack hits before it lands.
        let (openings, _) = shot(20, 35);
        assert_eq!(spans(&openings)[0], None);
    }

    #[test]
    fn an_attack_into_the_next_windup_is_after_one_and_before_the_other() {
        let (openings, punishes) = fight(&[
            (0, Plays(BOSS, 3000)),
            (30, Plays(BOSS, 3000)),
            (32, Plays(PLAYER, 3)),
            (35, Plays(PLAYER, 2)),
            // Something they shot, after they rolled.
            (37, Hits(PLAYER, BOSS)),
        ]);
        assert_eq!(spans(&openings)[0], Some((22, 40, false)));
        let found: Vec<_> = punishes
            .iter()
            .flatten()
            .map(|one| (one.place, one.hits))
            .collect();
        assert_eq!(found, [(Place::After, 1), (Place::Before(0), 1)]);
    }

    #[test]
    fn another_boss_can_leave_nothing_of_an_opening() {
        let (openings, _) = fight(&[
            (0, Plays(BOSS, 3000)),
            // It can hit until after the first one can again.
            (10, Plays(OTHER, 3002)),
            (21, Plays(BOSS, 3000)),
        ]);
        assert_eq!(spans(&openings)[0], Some((31, 31, false)));
    }

    #[test]
    fn an_opening_begins_once_the_player_can_act() {
        let (openings, _) = fight(&[
            (0, Plays(BOSS, 3000)),
            // On the ground, hit once more and getting up.
            (21, Plays(PLAYER, 5)),
            (23, Plays(PLAYER, 5)),
            (28, Plays(PLAYER, 1)),
            (40, Plays(BOSS, 3000)),
            // Hit by the first part, and up again before the second.
            (51, Plays(PLAYER, 5)),
            (57, Plays(PLAYER, 1)),
            (80, Plays(BOSS, 3000)),
            // Until the end.
            (101, Plays(PLAYER, 5)),
        ]);
        let down: Vec<_> = openings.iter().flatten().map(|one| one.down).collect();
        assert_eq!(
            spans(&openings),
            [
                Some((28, 50, false)),
                Some((62, 90, false)),
                Some((200, 200, true)),
            ]
        );
        assert_eq!(down, [true, false, true]);
    }

    #[test]
    fn the_time_between_two_parts_is_an_opening_unless_another_boss_uses_it() {
        let found = found(&[
            (0, Plays(BOSS, 3000)),
            // Its first part comes in between.
            (6, Plays(OTHER, 3000)),
            (40, Plays(BOSS, 3000)),
        ]);
        let between = |place: usize| -> Vec<_> {
            let found = found.between[place].iter();
            found
                .map(|(before, next, one)| (*before, *next, one.from / TENTH, one.until / TENTH))
                .collect()
        };
        assert_eq!(between(0), [(0, 1, 12, 16)]);
        assert_eq!(between(2), [(0, 1, 52, 60)]);
    }

    #[test]
    fn a_stance_break_lasts_until_the_boss_does_something_else() {
        let found = found(&[
            (0, Plays(BOSS, 3000)),
            (15, Plays(BOSS, 8000)),
            // A critical hit, and getting up.
            (40, Plays(BOSS, 11_000)),
            (70, Plays(BOSS, 0)),
            (90, Plays(BOSS, 3000)),
            // Until the end of the fight.
            (130, Plays(BOSS, 8000)),
        ]);
        let breaks: Vec<_> = (found.stance_breaks.iter())
            .map(|breaks| {
                let breaks = breaks.iter().map(|one| Some(*one));
                spans(&breaks.collect::<Vec<_>>())
            })
            .collect();
        assert_eq!(
            breaks,
            [vec![Some((15, 70, false))], vec![Some((130, 200, true))],]
        );
    }

    #[test]
    fn an_opening_through_a_part_goes_on_until_what_comes_after_it() {
        let found = found(&[
            (0, Plays(BOSS, 3000)),
            // Through the first part, until the second one.
            (8, Plays(PLAYER, 3)),
            (13, Plays(PLAYER, 1)),
            // Through the second one, until the next attack.
            (18, Plays(PLAYER, 3)),
            (23, Plays(PLAYER, 1)),
            // Through nothing.
            (25, Plays(PLAYER, 3)),
            (28, Plays(PLAYER, 1)),
            (40, Plays(BOSS, 3000)),
        ]);
        let through: Vec<_> = (found.through[0].iter())
            .map(|one| {
                one.map(|(first, last, one)| (first, last, one.from / TENTH, one.until / TENTH))
            })
            .collect();
        assert_eq!(through, [Some((0, 0, 8, 20)), Some((1, 1, 18, 50)), None]);
    }

    #[test]
    fn a_punish_is_what_the_player_does_until_they_do_something_else() {
        let (_, punishes) = fight(&[
            (0, Stance(80)),
            (0, Plays(BOSS, 3000)),
            // Over before the first part.
            (2, Plays(PLAYER, 3)),
            (8, Plays(PLAYER, 1)),
            // Two in a row while the second part comes, and nobody hits.
            (15, Plays(PLAYER, 3)),
            (18, Plays(PLAYER, 3)),
            (23, Plays(PLAYER, 2)),
            // After it: one hit of two swings, then hit by something.
            (25, Plays(PLAYER, 4)),
            (30, Hits(PLAYER, BOSS)),
            (31, Stance(60)),
            (32, Hits(PLAYER, OTHER)),
            (33, Hits(OTHER, PLAYER)),
            (33, Plays(PLAYER, 5)),
        ]);
        let [punishes] = &punishes[..] else {
            panic!("{punishes:?}");
        };
        let places: Vec<_> = punishes.iter().map(|one| one.place).collect();
        assert_eq!(
            places,
            [Place::Before(0), Place::During(1, 1), Place::After]
        );
        assert_eq!(punishes[1].chain.moves, ["R1", "R1"]);
        assert_eq!(punishes[1].chain.end, End::Dodge(Doing::Rolling));
        assert_eq!((punishes[1].hits, punishes[1].was_hit), (0, false));
        let last = &punishes[2];
        assert_eq!((last.hits, last.damage, last.was_hit), (1, 100, true));
        assert_eq!(last.stance, 20.);
        assert_eq!(last.chain.end, End::Cut);
    }

    #[test]
    fn hitting_a_staggered_boss_answers_none_of_its_attacks() {
        let (_, punishes) = fight(&[
            (0, Plays(BOSS, 3000)),
            (25, Plays(BOSS, 8000)),
            // Another one goes on meanwhile, and wasn't what they tried to hit.
            (28, Plays(OTHER, 3000)),
            (30, Plays(PLAYER, 4)),
            (35, Hits(PLAYER, BOSS)),
        ]);
        assert_eq!(punishes, [vec![], vec![]]);
    }
}
