//! A recorded try of an attack in the whole combo that it was a part of.
use super::{
    Attacks, forms_of, fought,
    single::{Try, What},
};
use crate::fights::book::{Book, Story};
use veyveytool_fights::{
    Ticks,
    attacks::Tried,
    uses::{Use, attack},
};

/// What is shown before the combo began and after it was over.
const BEFORE: Ticks = 5_000_000;
const AFTER: Ticks = 15_000_000;

/// One recorded time that an attack came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recorded {
    /// The ID of the fight, the place of the use in its story, and that of the attack in
    /// [`Tried::attacks`].
    pub fight: i64,
    pub place: usize,
    pub nth: usize,
    /// What comes after the combo is of interest until then.
    pub until: Ticks,
}

/// What both did from shortly before a combo until shortly after it.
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
}

/// An attack of the boss.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// The number of its animation, the same in every phase.
    pub number: i32,
    pub from: Ticks,
    pub until: Ticks,
    /// When it could hit.
    pub blows: Vec<(Ticks, Ticks)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Did {
    pub what: What,
    pub from: Ticks,
    pub until: Ticks,
}

fn sections(one: &Use, tried: &Tried) -> Vec<Section> {
    let sections = one.attacks().filter_map(|played| {
        let nth = tried.attacks.iter().position(|other| other.at == played.at);
        let threats = tried.threats.iter();
        let blows = threats.filter(|threat| Some(threat.attack) == nth);
        Some(Section {
            number: attack(played.id)?,
            from: played.at,
            until: one.over(played).min(played.end()),
            blows: blows.map(|threat| threat.span()).collect(),
        })
    });
    sections.collect()
}

fn moves(story: &Story, from: Ticks, until: Ticks) -> Vec<Did> {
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

/// `None` when the fight is gone. `lists` has what is known about the attacks.
pub fn recap(book: &Book, lists: &[Attacks], which: Recorded) -> Option<Recap> {
    let entries = &book.entries;
    let entry = entries.iter().position(|entry| entry.id == which.fight)?;
    let tried = fought(book, &forms_of(lists)).swap_remove(entry).tried;
    let story = &entries[entry].story;
    let one = story.uses.get(which.place)?;
    let played = tried.get(which.place)?.attacks.get(which.nth)?;
    let from = one.at.saturating_sub(BEFORE);
    // It can take long until the next one begins.
    let last = one.animations.last().map(|played| played.end());
    let over = last.map_or(one.until, |end| end.min(one.until));
    let until = (over + AFTER).max(which.until);
    let uses = story.uses.iter().zip(&tried);
    let uses = uses.filter(|(other, _)| other.thing == one.thing);
    let attacks = uses.flat_map(|(one, tried)| sections(one, tried));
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
        let lists = attacks::list(&book, &all_of(&[true]), &forms, &[]).0;
        let of = |until| {
            let which = Recorded {
                fight: book.entries[0].id,
                place: 0,
                nth: 1,
                until,
            };
            recap(&book, &lists, which).unwrap()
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
}
