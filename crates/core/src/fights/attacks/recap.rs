//! A recorded try of an attack in the whole combo that it was a part of, or of some attacks of
//! one.
use super::{
    Attacks, Form, Outcomes,
    replies::{After, Reply},
    single::{Try, What},
    told_by,
};
use crate::fights::book::{Book, Story};
use veyveytool_fights::{Ticks, attacks::Tried, uses::Use};

/// What is shown before the combo began and after it was over.
const BEFORE: Ticks = 5_000_000;
const AFTER: Ticks = 15_000_000;
const SECOND: f32 = 10_000_000.;

/// One recorded time that an attack came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recorded {
    /// The ID of the fight, the place of the use in its story, and that of the attack in
    /// [`Tried::attacks`].
    pub fight: i64,
    pub place: usize,
    pub nth: usize,
    /// The last one of interest, when it is about several and not about the rest of the combo.
    pub last: Option<usize>,
    /// What comes after the combo is of interest until then.
    pub until: Ticks,
}

/// What both did from shortly before a combo, or some attacks of it, until shortly after that.
#[derive(Clone, Debug, PartialEq)]
pub struct Recap {
    /// The boss.
    pub thing: u32,
    pub from: Ticks,
    pub until: Ticks,
    /// When the attack that it is about began, and when its animation was at 0, which can be
    /// earlier.
    pub begun: Ticks,
    pub zero: Ticks,
    pub attacks: Vec<Section>,
    /// What the player did.
    pub moves: Vec<Did>,
    /// When they were hit.
    pub hits: Vec<Ticks>,
    /// From when they were free after a punish until something could hit them.
    pub spare: Vec<(Ticks, Ticks)>,
}

/// An attack of the boss.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// What it is told by, see [`Single::number`](super::single::Single::number).
    pub number: i32,
    pub from: Ticks,
    pub until: Ticks,
    /// When it could hit.
    pub blows: Vec<(Ticks, Ticks)>,
    /// Whether this is about it.
    pub is_it: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Did {
    pub what: What,
    pub from: Ticks,
    pub until: Ticks,
}

/// `about` has the attacks that this is about, by when they began.
fn sections(one: &Use, tried: &Tried, form: Option<&Form>, about: &[Ticks]) -> Vec<Section> {
    let sections = one.attacks().filter_map(|played| {
        let nth = tried.attacks.iter().position(|other| other.at == played.at);
        let threats = tried.threats.iter();
        let blows = threats.filter(|threat| Some(threat.attack) == nth);
        Some(Section {
            number: told_by(form, played.id)?,
            from: played.at,
            until: one.over(played).min(played.end()),
            blows: blows.map(|threat| threat.span()).collect(),
            is_it: about.contains(&played.at),
        })
    });
    sections.collect()
}

pub(super) fn moves(story: &Story, from: Ticks, until: Ticks) -> Vec<Did> {
    let did = story.player.all();
    let ends = did.iter().skip(1).map(|next| next.at);
    let did = did.iter().zip(ends.chain([Ticks::MAX]));
    let during = did.filter(|(did, end)| did.at < until && *end > from);
    let did = during.map(|(did, end)| Did {
        what: What::of(did),
        from: did.at.max(from),
        until: end.min(until),
    });
    did.collect()
}

/// What the player did during an attack, from its animation's start until the boss did something
/// else.
pub fn moves_in(book: &Book, one: &Try) -> Vec<Did> {
    let entry = book.entries.iter().find(|entry| entry.id == one.fight);
    entry.map_or_else(Vec::new, |entry| moves(&entry.story, one.zero, one.until))
}

/// What the player did to a boss after some attacks of one use.
fn replies(lists: &[Attacks], which: Recorded, last: usize) -> impl Iterator<Item = &Reply> {
    let singles = lists.iter().flat_map(|list| &list.singles.attacks);
    singles.flat_map(move |single| {
        single.replies.iter().filter(move |reply| {
            let one = single.during(reply.during);
            (one.fight, one.place) == (which.fight, which.place)
                && (which.nth..=last).contains(&one.nth)
        })
    })
}

/// `None` when the fight is gone.
pub fn recap(
    book: &Book,
    (lists, outcomes): (&[Attacks], &Outcomes),
    which: Recorded,
) -> Option<Recap> {
    let entry = book.entries.iter().find(|entry| entry.id == which.fight)?;
    let outcomes = outcomes.get(&which.fight)?;
    let story = &entry.story;
    let one = story.uses.get(which.place)?;
    let last = which.last.unwrap_or(which.nth);
    let tried = &outcomes.get(which.place)?.tried;
    let about = tried.attacks.get(which.nth..=last)?;
    let played = about.first()?;
    // How much time a punish left is of interest, too.
    let spare = replies(lists, which, last).filter_map(|reply| {
        let threat = reply.threat.filter(|threat| threat.spare > 0.)?;
        let is_known = matches!(reply.next, After::Attack(_) | After::Shot);
        is_known.then(|| (reply.free, reply.free + (threat.spare * SECOND) as Ticks))
    });
    let mut spare: Vec<(Ticks, Ticks)> = spare.collect();
    spare.sort_unstable();
    // It can take long until the next one begins.
    let (from, over) = match which.last {
        Some(_) => {
            let last = about.last()?;
            (played.at, one.over(last).min(last.end()))
        }
        None => {
            let last = one.animations.last().map(|played| played.end());
            let over = last.map_or(one.until, |end| end.min(one.until));
            (one.at, over)
        }
    };
    // What it shot can still hit long after that.
    let threats = outcomes.get(which.place)?.tried.threats.iter();
    let threats = threats.filter(|threat| (which.nth..=last).contains(&threat.attack));
    let ends = threats.map(|threat| threat.span().1.max(threat.when()));
    let over = ends.fold(over, Ticks::max);
    let from = from.saturating_sub(BEFORE);
    let mut until = (over + AFTER).max(which.until);
    if let Some((_, end)) = spare.last().filter(|_| which.last.is_some()) {
        until = until.max(end + BEFORE);
    }
    let about: Vec<Ticks> = about.iter().map(|played| played.at).collect();
    let uses = story.uses.iter().zip(outcomes);
    let uses = uses.filter(|(other, _)| other.thing == one.thing);
    let param = story.bosses().find(|(thing, _)| *thing == one.thing);
    let list = param.and_then(|(_, param)| lists.iter().find(|list| list.is_of(param)));
    let form = list.map(|list| &*list.form);
    let attacks = uses.flat_map(|(one, outcome)| sections(one, &outcome.tried, form, &about));
    let is_during = |section: &Section| section.from < until && section.until > from;
    let taken = story.taken().map(|(at, _)| at);
    Some(Recap {
        thing: one.thing,
        from,
        until,
        begun: played.at,
        zero: played.zero(),
        attacks: attacks.filter(is_during).collect(),
        moves: moves(story, from, until),
        hits: taken.filter(|at| (from..until).contains(at)).collect(),
        spare,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fights::attacks::{
        self, Form,
        single::tests::{ROLL, WALK, window},
        tests::{
            Does::{Hits, Moves, Pick, Plays},
            ONE, all_of, book_of,
        },
    };
    use std::{
        collections::{BTreeMap, HashMap},
        sync::Arc,
    };
    use veyveytool_fights::attacks::Window;

    #[test]
    fn a_try_has_its_whole_combo_and_what_came_right_after() {
        // Every animation is 1 s long. The next combo begins long after this one.
        let fight = [
            (0, Moves(WALK)),
            (10, Pick(1, 7)),
            (10, Plays(1, 3000)),
            (18, Moves(ROLL)),
            (22, Plays(1, 3001)),
            (24, Moves(WALK)),
            (26, Hits(1, 900)),
            (40, Plays(1, 0)),
            (90, Pick(1, 7)),
            (90, Plays(1, 3000)),
        ];
        let book = book_of(&[&fight]);
        let blow = || vec![window(0.3, 0.5)];
        let form = Form {
            moves: Some(attacks::Moves::new([(3000, blow()), (3001, blow())])),
            acts: BTreeMap::from([(7, vec![3000, 3001])]),
            ..Form::default()
        };
        let forms = HashMap::from([(ONE, Arc::new(form))]);
        let (lists, outcomes) = attacks::list(&book, &all_of(&[true]), &forms, &[]);
        let of = |until| {
            let which = Recorded {
                fight: book.entries[0].id,
                place: 0,
                nth: 1,
                last: None,
                until,
            };
            recap(&book, (&lists, &outcomes), which).unwrap()
        };
        let found = of(0);
        let tenths = |at: Ticks| at / 1_000_000;
        // Half a second before it, and one and a half after its last attack.
        assert_eq!((tenths(found.from), tenths(found.until)), (5, 47));
        assert_eq!(tenths(found.begun), 22);
        let sections = found.attacks.iter().map(|one| {
            let (from, until) = one.blows[0];
            let times = [one.from, from, until, one.until].map(tenths);
            (one.number, times)
        });
        assert_eq!(
            sections.collect::<Vec<_>>(),
            [(3000, [10, 13, 15, 20]), (3001, [22, 25, 27, 32])]
        );
        let moves = found.moves.iter();
        let moves = moves.map(|did| (did.what.name(), tenths(did.from), tenths(did.until)));
        assert_eq!(
            moves.collect::<Vec<_>>(),
            [("Walked", 5, 18), ("Rolled", 18, 24), ("Walked", 24, 47)]
        );
        assert_eq!(found.hits.into_iter().map(tenths).collect::<Vec<_>>(), [26]);
        // Until the attack that a punish left time for.
        let longer = of(91_000_000);
        assert_eq!(tenths(longer.until), 91);
        assert_eq!(longer.attacks.len(), 3);
    }

    #[test]
    fn a_try_goes_on_until_what_the_attack_shot_is_over() {
        let fight = [
            (10, Pick(1, 7)),
            (10, Plays(1, 3000)),
            (20, Plays(1, 0)),
            (62, Hits(1, 900)),
        ];
        let book = book_of(&[&fight]);
        // It flies for 5 s.
        let shot = Window {
            is_melee: false,
            reach: vec![30.; 150],
            ..window(0.3, 0.5)
        };
        let form = Form {
            moves: Some(attacks::Moves::new([(3000, vec![shot])])),
            ..Form::default()
        };
        let forms = HashMap::from([(ONE, Arc::new(form))]);
        let (lists, outcomes) = attacks::list(&book, &all_of(&[true]), &forms, &[]);
        for last in [None, Some(0)] {
            let which = Recorded {
                fight: book.entries[0].id,
                place: 0,
                nth: 0,
                last,
                until: 0,
            };
            let found = recap(&book, (&lists, &outcomes), which).unwrap();
            // It is dangerous for 0.1 s where it lands, and then there are 1.5 s more.
            assert_eq!(found.until / 1_000_000, 78);
        }
    }

    #[test]
    fn some_attacks_of_a_combo_come_with_what_a_punish_left_after_them() {
        const R1: i32 = 30_000;
        let fight = [
            (0, Moves(WALK)),
            (10, Pick(1, 7)),
            (10, Plays(1, 3000)),
            (20, Plays(1, 3001)),
            (26, Moves(R1)),
            (30, Plays(1, 3000)),
            (34, Moves(WALK)),
            (40, Plays(1, 3001)),
            (50, Plays(1, 0)),
        ];
        let book = book_of(&[&fight]);
        let form = Form {
            // The one that comes after it takes long to hit.
            moves: Some(attacks::Moves::new([
                (3000, vec![window(0.8, 0.9)]),
                (3001, vec![window(0.3, 0.5)]),
            ])),
            ..Form::default()
        };
        let forms = HashMap::from([(ONE, Arc::new(form))]);
        let (lists, outcomes) = attacks::list(&book, &all_of(&[true]), &forms, &[]);
        let which = Recorded {
            fight: book.entries[0].id,
            place: 0,
            nth: 0,
            last: Some(1),
            until: 0,
        };
        let found = recap(&book, (&lists, &outcomes), which).unwrap();
        let tenths = |at: Ticks| at / 1_000_000;
        assert_eq!((tenths(found.from), tenths(found.until)), (5, 45));
        let about: Vec<_> = found.attacks.iter().map(|one| one.is_it).collect();
        assert_eq!(about, [true, true, false, false]);
        // They are free after the R1, and it hits 0.8 s into the third attack.
        let spare: Vec<_> = found
            .spare
            .iter()
            .map(|(from, until)| (tenths(*from), tenths(*until)))
            .collect();
        assert_eq!(spare, [(34, 38)]);
    }
}
