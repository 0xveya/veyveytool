//! The combos of a boss, which can be followed attack by attack.
use super::{
    Form, Fought,
    recap::moves,
    single::{Singles, Try, What},
    told_by,
};
use crate::fights::{
    behavior::{RINGS, Spot},
    book::Book,
    scope::Scope,
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap},
    sync::Arc,
};
use veyveytool_fights::{Ticks, share::Share, side::SIDES, uses::attack};

/// All that a boss did in one use of an act.
#[derive(Clone, Debug, PartialEq)]
pub struct Combo {
    /// The number of the fight in the store, and the place of the use in its story.
    pub fight: i64,
    pub place: usize,
    /// `None` when the boss did it without picking an act.
    pub act: Option<u8>,
    /// Whether a practice tool made the boss do it.
    pub is_forced: bool,
    /// Where the player was when the boss picked it.
    pub spot: Option<Spot>,
    /// The same as in [`Tried::attacks`](veyveytool_fights::attacks::Tried::attacks), so
    /// without what only links two attacks.
    pub attacks: Vec<Came>,
    /// Whether something stopped the boss, so that more could have followed.
    pub is_cut: bool,
}

/// An attack in a combo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Came {
    /// What it is told by, see [`Single::number`](super::single::Single::number), and the
    /// number of its animation in this phase.
    pub number: i32,
    pub animation: i32,
    /// When its animation is at 0, even if it began later in there.
    pub zero: Ticks,
    pub at: Ticks,
    /// When the boss did something else.
    pub until: Ticks,
    /// Whether it got to where it can hit while that counts.
    pub can_hit: bool,
    /// When it hit the player first.
    pub hit: Option<Ticks>,
}

/// Attacks that come right after each other in a combo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Path {
    /// Whether the combo begins with them.
    pub is_start: bool,
    /// Their numbers.
    pub attacks: Vec<i32>,
}

impl Default for Path {
    /// How any combo begins.
    fn default() -> Self {
        Self {
            is_start: true,
            attacks: Vec::new(),
        }
    }
}

/// One time that a combo went a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Went {
    /// The place in [`Combos::all`], and that of the first attack in there.
    pub combo: usize,
    pub nth: usize,
}

/// What is right before or after some attacks in a combo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Beside {
    /// The attack with this number.
    Attack(i32),
    /// Nothing, as the combo begins or is over there.
    End,
    /// Something stopped the boss.
    Cut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub what: Beside,
    pub times: usize,
}

/// Those of one form of the boss, oldest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Combos {
    pub all: Vec<Combo>,
}

/// Those of every form in what `scope` has, by its NPC parameter.
pub(super) fn combos(
    fights: &[Fought],
    scope: &Scope,
    forms: &HashMap<u32, Arc<Form>>,
) -> HashMap<u32, Combos> {
    let mut found: HashMap<u32, Combos> = HashMap::new();
    for fight in fights {
        let (entry, story) = (fight.entry, &fight.entry.story);
        let until = scope.filters.until(entry);
        for (place, (one, tried)) in story.uses.iter().zip(&fight.tried).enumerate() {
            let Some(param) = fight.bosses.get(&one.thing) else {
                continue;
            };
            if tried.attacks.is_empty() || !scope.has(fight.place, entry, one.thing, one.at) {
                continue;
            }
            let form = forms.get(param).map(Arc::as_ref);
            let attacks = tried.attacks.iter().enumerate().map(|(nth, played)| {
                let threats = tried.threats.iter().filter(|threat| threat.attack == nth);
                let hits = threats.clone().filter_map(|threat| threat.hit);
                let counts = until.is_some_and(|until| played.at <= until);
                Came {
                    number: told_by(form, played.id).unwrap_or(played.id),
                    animation: played.id,
                    zero: played.zero(),
                    at: played.at,
                    until: one.over(played),
                    can_hit: counts && threats.count() > 0,
                    hit: hits.map(|hit| hit.at).min().filter(|_| counts),
                }
            });
            found.entry(*param).or_default().all.push(Combo {
                fight: entry.id,
                place,
                act: one.act(),
                is_forced: story.is_forced(one),
                spot: one.pick.map(|pick| Spot::new(pick.distance, pick.angle)),
                attacks: attacks.collect(),
                is_cut: one.interrupted,
            });
        }
    }
    found
}

impl Path {
    /// What a combo did when it went this path from its `nth` attack on.
    fn has(&self, combo: &Combo, nth: usize) -> bool {
        let there = combo.attacks[nth..].iter().map(|came| came.number);
        (!self.is_start || nth == 0) && there.take(self.attacks.len()).eq(self.attacks.clone())
    }

    /// The same without its last attacks, with one that goes on from there.
    pub fn then(&self, count: usize, number: i32) -> Self {
        let before = self.attacks.iter().take(count).copied();
        Self {
            is_start: self.is_start,
            attacks: before.chain([number]).collect(),
        }
    }

    /// The same with what is before it: an attack, or the beginning of the combo.
    pub fn after(&self, before: Beside) -> Self {
        let earlier = match before {
            Beside::Attack(number) => Some(number),
            Beside::End | Beside::Cut => None,
        };
        Self {
            is_start: earlier.is_none(),
            attacks: earlier.into_iter().chain(self.attacks.clone()).collect(),
        }
    }
}

/// Counts what there is, the most common first.
fn choices(all: impl Iterator<Item = Beside>) -> Vec<Choice> {
    let mut counts: BTreeMap<Beside, usize> = BTreeMap::new();
    for what in all {
        *counts.entry(what).or_default() += 1;
    }
    let choices = counts.into_iter();
    let mut choices: Vec<Choice> = choices
        .map(|(what, times)| Choice { what, times })
        .collect();
    choices.sort_by_key(|choice| Reverse(choice.times));
    choices
}

impl Combos {
    /// Every time that a combo went a path, oldest first.
    pub fn went(&self, path: &Path) -> impl Iterator<Item = Went> {
        self.all.iter().enumerate().flat_map(move |(combo, one)| {
            let places = 0..one.attacks.len();
            let places = places.filter(move |nth| path.has(one, *nth));
            places.map(move |nth| Went { combo, nth })
        })
    }

    /// Its attacks on the path.
    pub fn attacks(&self, went: Went, path: &Path) -> &[Came] {
        &self.all[went.combo].attacks[went.nth..][..path.attacks.len()]
    }

    /// What came after a path. That is any attack of a combo when it has none and doesn't have
    /// to begin one.
    pub fn next(&self, path: &Path) -> Vec<Choice> {
        choices(self.went(path).map(|went| {
            let combo = &self.all[went.combo];
            match combo.attacks.get(went.nth + path.attacks.len()) {
                Some(came) => Beside::Attack(came.number),
                None if combo.is_cut => Beside::Cut,
                None => Beside::End,
            }
        }))
    }

    /// What came before one.
    pub fn before(&self, path: &Path) -> Vec<Choice> {
        choices(self.went(path).map(|went| {
            let before = went.nth.checked_sub(1);
            before.map_or(Beside::End, |nth| {
                Beside::Attack(self.all[went.combo].attacks[nth].number)
            })
        }))
    }

    /// As much of a path as any combo went, or the most common attack if that is nothing. It
    /// only has no attack when there is no combo. An attack that isn't there can be there as
    /// another version of it.
    pub fn known(&self, path: &Path) -> Path {
        let mut path = path.clone();
        let there = || {
            let attacks = self.all.iter().flat_map(|one| &one.attacks);
            attacks.map(|came| came.number)
        };
        for number in &mut path.attacks {
            if !there().any(|other| other == *number) {
                let version = there().find(|other| attack(*other) == attack(*number));
                *number = version.unwrap_or(*number);
            }
        }
        while !path.attacks.is_empty() && self.went(&path).next().is_none() {
            path.attacks.pop();
        }
        if path.attacks.is_empty()
            && let Some(Beside::Attack(number)) = self.next(&path).first().map(|one| one.what)
        {
            path.attacks.push(number);
        }
        path
    }

    /// The path that the combo of one use went.
    pub fn of(&self, fight: i64, place: usize) -> Option<Path> {
        let mut all = self.all.iter();
        let combo = all.find(|one| (one.fight, one.place) == (fight, place))?;
        Some(Path {
            is_start: true,
            attacks: combo.attacks.iter().map(|came| came.number).collect(),
        })
    }

    /// The attack that an act mostly begins with.
    pub fn opener(&self, act: u8) -> Option<i32> {
        let ours = self.all.iter().filter(|one| one.act == Some(act));
        let first = choices(ours.map(|one| Beside::Attack(one.attacks[0].number)));
        match first.first()?.what {
            Beside::Attack(number) => Some(number),
            Beside::End | Beside::Cut => None,
        }
    }

    /// The act that combos on a path mostly were.
    pub fn act(&self, path: &Path) -> Option<u8> {
        let mut counts: BTreeMap<u8, usize> = BTreeMap::new();
        for act in self.went(path).filter_map(|one| self.all[one.combo].act) {
            *counts.entry(act).or_default() += 1;
        }
        let most = counts.into_iter().rev().max_by_key(|(_, count)| *count);
        most.map(|(act, _)| act)
    }

    /// How often the attacks on a path hit the player, out of the times that any of them could
    /// have.
    pub fn hit(&self, path: &Path) -> Share {
        let mut share = Share::default();
        for went in self.went(path) {
            let attacks = self.attacks(went, path);
            if attacks.iter().any(|came| came.can_hit) {
                share.add(attacks.iter().any(|came| came.hit.is_some()));
            }
        }
        share
    }

    /// How often the boss began a combo with an attack when the player was in each place, out
    /// of all that it picked itself: by [`SIDES`], and then by ring.
    pub fn positions(&self, number: i32) -> [[Share; RINGS.len() + 1]; SIDES.len()] {
        let mut shares = <[[Share; RINGS.len() + 1]; SIDES.len()]>::default();
        for one in self.all.iter().filter(|one| !one.is_forced) {
            if let Some(spot) = one.spot {
                shares[spot.side as usize][spot.ring].add(one.attacks[0].number == number);
            }
        }
        shares
    }

    /// Every time that a combo went a path, the most typical first: those in which nothing hit
    /// the player and they followed the rules, then of them those in which nothing stopped the
    /// boss before all of its attacks could hit, and then those in which the player did what
    /// they mostly do.
    pub fn typical(&self, book: &Book, singles: &Singles, path: &Path) -> Vec<Went> {
        let went: Vec<Went> = self.went(path).collect();
        let singles = singles.attacks.iter();
        let singles = singles.filter(|one| path.attacks.contains(&one.number));
        let tries = singles.flat_map(|single| single.tries.iter().chain(&single.broken));
        let tries = tries.map(|one| ((one.fight, one.place, one.nth), one));
        let tries: HashMap<_, &Try> = tries.collect();
        let entries = book.numbered();
        let tried = |went: Went, nth: usize| {
            let combo = &self.all[went.combo];
            tries.get(&(combo.fight, combo.place, went.nth + nth))
        };
        let is_clean = |went: Went| {
            let mut attacks = self.attacks(went, path).iter().enumerate();
            attacks.all(|(nth, came)| {
                let is_fair = tried(went, nth).is_none_or(|one| one.fair.counts());
                came.hit.is_none() && is_fair
            })
        };
        // Some attacks never can.
        let count = |went: &Went| {
            let attacks = self.attacks(*went, path).iter();
            attacks.filter(|came| came.can_hit).count()
        };
        let most = went.iter().map(count).max();
        let is_whole = |went: Went| Some(count(&went)) == most;
        let did = |went: Went| -> Vec<What> {
            let attacks = self.attacks(went, path);
            // It can be gone already.
            let entry = entries.get(&self.all[went.combo].fight);
            let (Some(entry), Some(first), Some(last)) = (entry, attacks.first(), attacks.last())
            else {
                return Vec::new();
            };
            let moves = moves(&entry.story, first.at, last.until).into_iter();
            let moves = moves.map(|did| did.what);
            moves.filter(|what| what.doing.is_timed()).collect()
        };
        // What is wrong with each, the worse first, so that none is the best.
        let wrong = |went: Went| (!is_clean(went), !is_whole(went));
        let all: Vec<((bool, bool), Vec<What>)> =
            went.iter().map(|one| (wrong(*one), did(*one))).collect();
        // What the best ones are like. Many did exactly the same.
        let mut usual: HashMap<&[What], usize> = HashMap::new();
        let least = all.iter().map(|(wrong, _)| *wrong).min();
        for (_, did) in all.iter().filter(|(wrong, _)| Some(*wrong) == least) {
            *usual.entry(did).or_default() += 1;
        }
        let mut unlike: HashMap<&[What], usize> = HashMap::new();
        let mut ranked = Vec::new();
        for (place, (wrong, did)) in all.iter().enumerate() {
            let unlike = *unlike.entry(did).or_insert_with(|| {
                let others = usual.iter();
                others
                    .map(|(other, times)| changes(did, other) * times)
                    .sum()
            });
            ranked.push((*wrong, unlike, place));
        }
        // Of those that are as good, the newest one.
        ranked.sort_by_key(|(wrong, unlike, place)| (*wrong, *unlike, Reverse(*place)));
        ranked.into_iter().map(|(.., place)| went[place]).collect()
    }
}

/// How many moves have to be added, left out or replaced to get from one row of them to the
/// other (the Levenshtein distance).
fn changes(one: &[What], other: &[What]) -> usize {
    let mut row: Vec<usize> = (0..=other.len()).collect();
    for (nth, own) in one.iter().enumerate() {
        let mut before = row[0];
        row[0] = nth + 1;
        for (place, their) in other.iter().enumerate() {
            let replaced = before + usize::from(own != their);
            before = row[place + 1];
            row[place + 1] = replaced.min(before + 1).min(row[place] + 1);
        }
    }
    row[other.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fights::attacks::{
        self, Attacks, Form,
        single::tests::{ROLL, WALK, window},
        tests::{
            Does::{self, Forces, Hits, Moves, Pick, Plays},
            ONE, all_of, book_of,
        },
    };
    use std::sync::Arc;
    use veyveytool_fights::rules::Rule;

    fn listed(fights: &[Vec<(Ticks, Does)>], rules: &[Rule]) -> (Book, Attacks) {
        let fights: Vec<&[(Ticks, Does)]> = fights.iter().map(Vec::as_slice).collect();
        let book = book_of(&fights);
        let moves = (3000..3004).map(|number| (number, vec![window(0.3, 0.5)]));
        let form = Form {
            moves: Some(attacks::Moves::new(moves)),
            ..Form::default()
        };
        let forms = HashMap::from([(ONE, Arc::new(form))]);
        let scope = all_of(&vec![true; fights.len()]);
        let lists = attacks::list(&book, &scope, &forms, rules).0;
        let list = lists.into_iter().find(|list| list.param == ONE);
        (book, list.unwrap())
    }

    /// Combos that begin 10 s after each other. Every attack takes 1 s, and something that is
    /// none ends the last one right then.
    fn fight(combos: &[(&[i32], i32)]) -> Vec<(Ticks, Does)> {
        let mut fight = Vec::new();
        for (nth, (attacks, end)) in (0..).zip(combos) {
            let begun = nth * 100;
            fight.push((begun, Pick(1, 7)));
            let attacks = (0..).zip(*attacks);
            fight.extend(attacks.map(|(nth, attack)| (begun + nth * 10, Plays(1, *attack))));
            let count = fight.iter().filter(|(at, _)| *at > begun).count() as Ticks;
            let is_cut = *end == STAGGER;
            fight.push((
                begun + 10 * (count + 1) - if is_cut { 5 } else { 0 },
                Plays(1, *end),
            ));
        }
        fight
    }
    const STAGGER: i32 = 8700;
    const STANDS: i32 = 0;

    fn path(is_start: bool, attacks: &[i32]) -> Path {
        Path {
            is_start,
            attacks: attacks.to_vec(),
        }
    }

    #[test]
    fn a_combo_is_followed_attack_by_attack() {
        let combos: [(&[i32], i32); 5] = [
            (&[3000, 3001, 3002], STANDS),
            // The same in another phase.
            (&[1_003_000, 1_003_001], STANDS),
            (&[3000, 3001], STAGGER),
            (&[3000, 3002], STANDS),
            (&[3003, 3000, 3001, 3000], STANDS),
        ];
        let (_, list) = listed(&[fight(&combos)], &[]);
        let combos = list.combos;
        use Beside::*;
        let named = |choices: Vec<Choice>| -> Vec<_> {
            choices.iter().map(|one| (one.what, one.times)).collect()
        };
        let next = |is_start, attacks: &[i32]| named(combos.next(&path(is_start, attacks)));
        assert_eq!(next(true, &[]), [(Attack(3000), 4), (Attack(3003), 1)]);
        assert_eq!(next(true, &[3000]), [(Attack(3001), 3), (Attack(3002), 1)]);
        assert_eq!(
            next(true, &[3000, 3001]),
            [(Attack(3002), 1), (End, 1), (Cut, 1)]
        );
        // Anywhere, twice in the last one.
        assert_eq!(next(false, &[])[0], (Attack(3000), 6));
        assert_eq!(
            next(false, &[3000]),
            [(Attack(3001), 4), (Attack(3002), 1), (End, 1)]
        );
        let before = named(combos.before(&path(false, &[3000])));
        assert_eq!(before, [(End, 4), (Attack(3001), 1), (Attack(3003), 1)]);
        // Only as far as any combo went, or else the most common beginning.
        let known = |is_start, attacks: &[i32]| combos.known(&path(is_start, attacks)).attacks;
        assert_eq!(known(true, &[3003, 3000, 3002]), [3003, 3000]);
        assert_eq!(known(true, &[3001]), [3000]);
        assert_eq!(known(false, &[3001]), [3001]);
    }

    #[test]
    fn a_path_hits_when_any_of_its_attacks_does() {
        let first: (&[i32], i32) = (&[3000, 3001, 3002], STANDS);
        let mut hit = fight(&[first, first]);
        // By the second attack of the first one.
        hit.push((14, Hits(1, 900)));
        hit.sort_by_key(|(at, _)| *at);
        let (_, list) = listed(&[hit], &[]);
        let hit = |is_start, attacks: &[i32]| {
            let share = list.combos.hit(&path(is_start, attacks));
            (share.some, share.all)
        };
        assert_eq!(hit(true, &[3000]), (0, 2));
        assert_eq!(hit(true, &[3000, 3001]), (1, 2));
        assert_eq!(hit(true, &[3000, 3001, 3002]), (1, 2));
        assert_eq!(hit(false, &[3002]), (0, 2));
    }

    #[test]
    fn the_most_typical_time_is_a_clean_one_with_the_usual_moves() {
        let with = |does: &[(Ticks, Does)]| {
            let mut fight = fight(&[(&[3000, 3001], STANDS)]);
            fight.extend([(0, Moves(WALK))].iter().chain(does));
            fight.sort_by_key(|(at, _)| *at);
            fight
        };
        const JUMP: i32 = 202_020;
        let roll = |at| [(at, Moves(ROLL)), (at + 4, Moves(WALK))];
        let fights = [
            with(&roll(3)),
            // Rolls twice.
            with(&[roll(3), roll(13)].concat()),
            with(&roll(4)),
            // Something else.
            with(&[(3, Moves(30_000)), (7, Moves(WALK)), (13, Moves(30_000))]),
            // The usual, but it hits them, and against the rules.
            with(&[&roll(3)[..], &[(14, Hits(1, 900))]].concat()),
            with(&[&roll(3)[..], &[(12, Moves(JUMP)), (14, Moves(WALK))]].concat()),
            // The usual, but the boss staggers before its second attack can hit.
            with(&[&roll(3)[..], &[(12, Plays(1, STAGGER))]].concat()),
        ];
        let (book, list) = listed(&fights, &[Rule::NoJump]);
        let typical = list
            .combos
            .typical(&book, &list.singles, &path(true, &[3000, 3001]));
        let order: Vec<_> = typical.iter().map(|went| went.combo).collect();
        assert_eq!(order, [2, 0, 1, 3, 6, 4, 5]);
    }

    #[test]
    fn a_position_has_what_the_boss_picked_there_itself() {
        let combo = |attack| -> (&[i32], i32) {
            match attack {
                3000 => (&[3000, 3001], STANDS),
                _ => (&[3001], STANDS),
            }
        };
        let mut fight = fight(&[combo(3000), combo(3001), combo(3000), combo(3000)]);
        // A practice tool made it do the last one.
        let last = fight.partition_point(|(at, _)| *at < 300);
        fight.insert(last, (290, Forces(1, 7)));
        let (_, list) = listed(&[fight], &[]);
        let here = |number| {
            let share = list.combos.positions(number)[0][0];
            (share.some, share.all)
        };
        assert_eq!((here(3000), here(3001)), ((2, 3), (1, 3)));
    }
}
