//! Moments of recorded fights that are kept as strategies.
use super::{
    attacks::{self, Attacks},
    book::{Book, BossAct, Entry},
    punishes::Move,
    weapons,
};
use veyveytool_fights::{
    Ticks,
    attacks::Came,
    player::{Did, Doing},
    record::{Event, Kind},
    uses,
    weapons::Wielded,
};
use veyveytool_notes::{Deed, Strat, StratPart, Target};

/// One attack of a boss in a recorded fight, with what the player did about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    /// The number of the fight in the store.
    pub fight: i64,
    /// The place of the use in its story.
    pub place: usize,
    /// When the punish began that this is about.
    pub punish: Option<Ticks>,
}

impl Moment {
    /// The moment of a strat, while its fight is there.
    pub fn of(strat: &Strat, book: &Book) -> Option<Self> {
        let of_fight = |entry: &&Entry| entry.began_at == strat.began_at;
        let entry = book.entries.iter().find(of_fight)?;
        let act = BossAct {
            param: strat.param,
            act: strat.act,
        };
        let story = &entry.story;
        let is_it = |one: &uses::Use| one.at == strat.at && story.act(one) == Some(act);
        Some(Self {
            fight: entry.id,
            place: story.uses.iter().position(is_it)?,
            punish: None,
        })
    }

    /// Whether both are about the same attack.
    pub fn is_with(self, other: Self) -> bool {
        (self.fight, self.place) == (other.fight, other.place)
    }

    /// All there is to show about it, and what a note about it belongs to. `lists` has
    /// what is known about the attacks.
    pub fn strat(self, book: &Book, lists: &[Attacks]) -> Option<(Strat, Vec<Target>)> {
        let nth = (book.entries.iter()).position(|entry| entry.id == self.fight)?;
        let entry = &book.entries[nth];
        let story = &entry.story;
        let one = story.uses.get(self.place)?;
        let (tried, opening) = attacks::outcome(book, (nth, self.place), lists)?;
        let punish = self.punish.and_then(|at| {
            let mut chains = story.player.chains().into_iter();
            chains.find(|chain| chain.at == at)
        });
        let over = story.events.last().map_or(one.until, |last| last.at);
        let until = match (&punish, opening) {
            (Some(chain), _) => chain.until,
            (None, Some(opening)) => opening.until,
            (None, None) => one.until,
        };
        let until = until.min(over);
        let deeds = deeds(story.player.all(), (one.at, until), over);
        let ends = deeds.last().map_or(until, |last| last.2).max(until);
        // What the player shot can land later, but nothing does once the fight is over.
        let lands = punish.as_ref().map_or(ends, |chain| chain.lands.max(ends));
        let lands = lands.min(over);
        let time = |at: Ticks| (at as f64 - one.at as f64) as f32 / 1e7;
        let parts = tried.threats.iter().map(|threat| {
            let (from, until) = threat.span();
            let did = match (threat.hit, threat.came, threat.answer) {
                (None, Came::Short { .. }, _) => "Out of reach",
                (_, _, answer) => answer.map_or("", |did| did.doing.name()),
            };
            StratPart {
                from: time(from),
                until: time(until),
                did: did.into(),
                hit: threat.hit.is_some(),
            }
        });
        let BossAct { param, act } = story.act(one)?;
        let attacks: Vec<i32> = tried.attacks.iter().map(|played| played.id).collect();
        let targets = targets(entry, one.thing, &attacks);
        let category = book.categories.iter().find(|one| one.id == entry.category);
        let strat = Strat {
            boss: book.boss.as_ref()?.key.clone(),
            param,
            act,
            attacks,
            category: category.map_or(String::new(), |one| one.name.clone()),
            weapon: weapons::wielded_name(match &punish {
                Some(chain) => story.wielded(chain),
                None => story.held(one.at).wielded(None),
            }),
            parts: parts.collect(),
            opening: opening.map(|opening| (time(opening.from), time(opening.until))),
            deeds: deeds
                .into_iter()
                .map(|(what, from, until)| Deed {
                    name: what.name(),
                    from: time(from),
                    until: time(until),
                    attack: matches!(what, What::Attacks(_)),
                })
                .collect(),
            damage: story.landed(one.thing, one.at, lands + 1),
            began_at: entry.began_at,
            at: one.at,
        };
        Some((strat, targets))
    }
}

/// What the player did for some time.
enum What {
    Did(Did),
    Attacks(Vec<&'static str>),
}

impl What {
    fn name(&self) -> String {
        match self {
            Self::Did(did) => did.name.unwrap_or(did.doing.name()).into(),
            Self::Attacks(names) => {
                let moves = Move {
                    names: names.clone(),
                    wielded: Wielded::Both([0; 2]),
                };
                moves.name()
            }
        }
    }
}

/// What the player did in between, and from when until when. Attacks right after each
/// other are one. What began in time is shown until it ends, `over` at the latest.
fn deeds(all: &[Did], (from, until): (Ticks, Ticks), over: Ticks) -> Vec<(What, Ticks, Ticks)> {
    let mut found: Vec<(What, Ticks, Ticks)> = Vec::new();
    for (place, did) in all.iter().enumerate() {
        let ends = all.get(place + 1).map_or(over, |next| next.at);
        if ends <= from || did.doing == Doing::Standing {
            continue;
        }
        let begins = did.at.max(from);
        if begins >= until {
            break;
        }
        let ends = match did.doing.is_timed() {
            true => ends,
            false => ends.min(until),
        };
        if did.doing == Doing::Attacking {
            let name = did.name.unwrap_or("Attack");
            match found.last_mut() {
                Some((What::Attacks(names), _, last)) if *last == begins => {
                    names.push(name);
                    *last = ends;
                }
                _ => found.push((What::Attacks(vec![name]), begins, ends)),
            }
        } else {
            found.push((What::Did(*did), begins, ends));
        }
    }
    found
}

/// The boss and each of the attacks, as notes know them.
fn targets(entry: &Entry, boss: u32, attacks: &[i32]) -> Vec<Target> {
    let mut things = entry
        .story
        .events
        .iter()
        .filter_map(|timed| match &timed.event {
            Event::Thing(thing) if thing.kind == Kind::Boss => Some(thing),
            _ => None,
        });
    let Some(chr) = things
        .find(|thing| thing.number == boss)
        .map(|one| one.model)
    else {
        return Vec::new();
    };
    let mut targets = vec![Target::Boss { chr }];
    for animation in attacks.iter().filter_map(|id| uses::attack(*id)) {
        let Ok(animation) = u32::try_from(animation) else {
            continue;
        };
        let attack = Target::Attack { chr, animation };
        if !targets.contains(&attack) {
            targets.push(attack);
        }
    }
    targets
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fights::{
        attacks::{
            Form,
            tests::{Does, ONE, TENTH, book_of},
        },
        scope::Scope,
    };
    use std::{collections::HashMap, sync::Arc};
    use veyveytool_fights::attacks::{Moves, Window};

    #[test]
    fn a_strat_has_what_was_done_about_the_attack_until_the_punish_ended() {
        let book = book_of(&[&[
            // Walks before the attack already, rolls, and hits twice in a row.
            (0, Does::Moves(20_100)),
            (10, Does::Pick(1, 7)),
            (10, Does::Plays(1, 3000)),
            (14, Does::Moves(27_100)),
            (20, Does::Moves(42_030_000)),
            (22, Does::Lands(1, 90)),
            (26, Does::Moves(42_030_010)),
            (28, Does::Lands(1, 80)),
            (32, Does::Moves(20_100)),
            // Something they shot.
            (40, Does::Lands(1, 5)),
            (60, Does::Pick(1, 8)),
            (61, Does::Plays(1, 3000)),
            (68, Does::Moves(42_030_000)),
            (70, Does::Lands(1, 1000)),
        ]]);
        let window = Window {
            from: 0.5,
            until: 0.6,
            attacks: Vec::new(),
            reach: Vec::new(),
            is_melee: true,
        };
        let form = Arc::new(Form {
            moves: Some(Moves::new([(3000, vec![window])])),
            ..Form::default()
        });
        let forms = HashMap::from([(ONE, form)]);
        let scope = Scope {
            fights: vec![true],
            ..Scope::default()
        };
        let lists = attacks::list(&book, &scope, &forms, &[]).0;
        let moment = Moment {
            fight: book.entries[0].id,
            place: 0,
            punish: Some(20 * TENTH),
        };
        let (strat, targets) = moment.strat(&book, &lists).unwrap();
        let deeds: Vec<_> = strat.deeds.iter().collect();
        let deeds = deeds
            .into_iter()
            .map(|one| (&*one.name, one.from, one.until));
        assert_eq!(
            deeds.collect::<Vec<_>>(),
            [
                ("Walked", 0., 0.4),
                ("Rolled", 0.4, 1.),
                ("R1 × 2", 1., 2.2)
            ]
        );
        assert_eq!((strat.param, strat.act, strat.damage), (ONE, 7, 175));
        assert_eq!((strat.parts.len(), &*strat.parts[0].did), (1, "Rolled"));
        assert_eq!(
            targets[1],
            Target::Attack {
                chr: 0,
                animation: 3000
            }
        );
        // It finds back to where it came from.
        assert!(Moment::of(&strat, &book).unwrap().is_with(moment));
    }

    #[test]
    fn the_last_blow_of_a_fight_is_all_that_a_strat_of_it_landed() {
        let book = book_of(&[&[
            (10, Does::Pick(1, 7)),
            (10, Does::Plays(1, 3000)),
            (20, Does::Moves(42_030_000)),
            (22, Does::Lands(1, 90)),
        ]]);
        let moment = Moment {
            fight: book.entries[0].id,
            place: 0,
            punish: Some(20 * TENTH),
        };
        let (strat, _) = moment.strat(&book, &[]).unwrap();
        assert_eq!(strat.damage, 90);
    }

    #[test]
    fn a_strat_is_of_its_own_fight_after_another_was_deleted() {
        let attack = [(10, Does::Pick(1, 7)), (10, Does::Plays(1, 3000))];
        let hit = [attack[0], attack[1], (15, Does::Hits(1, 900))];
        let mut book = book_of(&[&hit, &attack]);
        let window = Window {
            from: 0.5,
            until: 0.6,
            attacks: Vec::new(),
            reach: Vec::new(),
            is_melee: true,
        };
        let form = Form {
            moves: Some(Moves::new([(3000, vec![window])])),
            ..Form::default()
        };
        let forms = HashMap::from([(ONE, Arc::new(form))]);
        let scope = Scope {
            fights: vec![true; 2],
            ..Scope::default()
        };
        let before = attacks::list(&book, &scope, &forms, &[]).0;
        book.entries.remove(0);
        let moment = Moment {
            fight: book.entries[0].id,
            place: 0,
            punish: None,
        };
        let (strat, _) = moment.strat(&book, &before).unwrap();
        assert!(!strat.parts[0].hit);
    }

    #[test]
    fn a_strat_knows_how_far_the_attack_reaches_from_other_fights() {
        // The game's files say 4 m, but it hit at 5 m once.
        let fight = |hits: &[(Ticks, Does)]| {
            let mut fight = vec![
                (0, Does::Away(1, 500)),
                (0, Does::Moves(20_100)),
                (10, Does::Pick(1, 7)),
                (10, Does::Plays(1, 3000)),
                (18, Does::Moves(27_100)),
                (40, Does::Plays(1, 0)),
            ];
            fight.extend(hits);
            fight
        };
        let book = book_of(&[&fight(&[(20, Does::Hits(1, 900))]), &fight(&[])]);
        let window = Window {
            from: 1.,
            until: 1.2,
            attacks: vec![1],
            reach: vec![4.; 6],
            is_melee: true,
        };
        let form = Form {
            moves: Some(Moves::new([(3000, vec![window])])),
            ..Form::default()
        };
        let forms = HashMap::from([(ONE, Arc::new(form))]);
        let moment = Moment {
            fight: book.entries[1].id,
            place: 0,
            punish: None,
        };
        // Also when the page leaves that fight out.
        for counts in [true, false] {
            let scope = Scope {
                fights: vec![true, counts],
                ..Scope::default()
            };
            let lists = attacks::list(&book, &scope, &forms, &[]).0;
            let (strat, _) = moment.strat(&book, &lists).unwrap();
            assert_eq!(strat.parts[0].did, "Rolled");
        }
    }
}
