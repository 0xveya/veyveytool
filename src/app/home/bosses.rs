//! Everything there is for a boss: where it is, saves before it, notes, and
//! how it went.
use super::*;
use std::{cell::RefCell, collections::HashSet, hash::Hasher as _, rc::Rc};
use veyveytool_core::{fights::summary, ready};
use veyveytool_fights::attempt::Outcome;
use veyveytool_saves::meta::Link;

/// Where a boss is on the map of its game.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct Spot {
    pub(in crate::app) id: String,
    name: String,
    /// Its place in the list of the map.
    pub(in crate::app) index: usize,
}

/// How the recorded fights against a boss went.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::app) struct Record {
    pub(in crate::app) attempts: usize,
    pub(in crate::app) kills: usize,
    /// The fewest hits of a fight that was won.
    pub(in crate::app) fewest_hits: Option<usize>,
    /// The least health it had left in one that wasn't.
    pub(in crate::app) least_left: Option<f32>,
}

impl Record {
    fn of(fights: &[summary::Summary]) -> Self {
        let is_kill = |fight: &&summary::Summary| {
            matches!(fight.outcome, Outcome::Killed | Outcome::KilledAfterFailing)
        };
        let kills = || fights.iter().filter(is_kill);
        let left =
            (fights.iter().filter(|fight| !is_kill(fight))).filter_map(|fight| fight.boss_left);
        Self {
            attempts: fights.len(),
            kills: kills().count(),
            fewest_hits: kills().map(|fight| fight.hits).min(),
            least_left: left.min_by(f32::total_cmp),
        }
    }
}

type Key = (Game, String);
/// The bosses of a game, and what they were made of.
type Kept = (u64, Rc<[Listed]>);

#[derive(Default)]
pub(in crate::app) struct Known {
    spots: RefCell<HashMap<Key, Option<Spot>>>,
    /// The bosses in the order they are listed.
    listed: RefCell<HashMap<Game, Kept>>,
    /// What was read of the fights, and after how many changes.
    records: HashMap<Key, (u64, Option<Record>)>,
}

/// A boss that Home lists.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct Listed {
    pub(in crate::app) name: String,
    /// Tells it from others with its name, if the game's files could be read.
    pub(in crate::app) key: Option<String>,
    pub(in crate::app) is_pinned: bool,
}

/// How far the name of a place or a fight is from the one of a boss, which the
/// game's files may have shorter: 0 if they are the same, `None` if it's
/// another boss. `Rennala` is in `Rennala, Queen of the Full Moon`, and `Omen`
/// isn't in `Margit, the Fell Omen`.
fn distance(own: &str, boss: &str) -> Option<usize> {
    if own.eq_ignore_ascii_case(boss) {
        return Some(0);
    }
    let own = own.to_lowercase();
    let boss = boss.to_lowercase();
    let boss = boss.split([',', '(', '/']).next().unwrap_or(&boss).trim();
    if boss.is_empty() {
        return None;
    }
    let is_it = own
        .split(" & ")
        .flat_map(|part| part.split(" and "))
        .any(|part| {
            (part.strip_prefix(boss)).is_some_and(|rest| {
                let rest = rest.strip_prefix('s').unwrap_or(rest);
                rest.chars()
                    .next()
                    .is_none_or(|next| !next.is_alphanumeric())
            })
        });
    is_it.then(|| 1 + own.len().saturating_sub(boss.len()))
}

/// Pinned ones first, then by their place, and those without one last.
fn sorted(mut bosses: Vec<Listed>, place: impl Fn(&str) -> Option<(bool, usize)>) -> Rc<[Listed]> {
    bosses.sort_by_cached_key(|boss| {
        (
            !boss.is_pinned,
            place(&boss.name).unwrap_or((true, usize::MAX)),
        )
    });
    bosses.into()
}

/// Those that match what was typed, the best ones first.
fn matching(bosses: Rc<[Listed]>, filter: &str) -> Rc<[Listed]> {
    if filter.trim().is_empty() {
        return bosses;
    }
    let mut finder = veyveytool_fuzzy::Finder::default();
    finder.set_rows(bosses.iter().map(|boss| (&boss.name, "")));
    let found = finder.search(filter).into_iter();
    found.map(|at| bosses[at].clone()).collect()
}

impl Desktop {
    /// The bosses of a game that match what was typed. `None` while they are
    /// being read.
    pub(in crate::app) fn listed_bosses(&self, game: Game) -> Option<Rc<[Listed]>> {
        Some(matching(self.known_bosses(game)?, &self.home.boss_filter))
    }

    /// The names of the splits in the runs of a game.
    fn split_names(&self, game: Game) -> impl Iterator<Item = &str> {
        let runs = self.saves.runs.entries.iter();
        runs.filter(move |run| run.is_in(game_id(game)))
            .flat_map(|run| run.splits.iter().map(|split| split.name.as_str()))
    }

    /// All bosses of a game, made anew if something they come from changed.
    /// `None` while they are being read.
    pub(in crate::app) fn known_bosses(&self, game: Game) -> Option<Rc<[Listed]>> {
        let mut stamp = std::hash::DefaultHasher::new();
        for name in self.split_names(game) {
            stamp.write(name.as_bytes());
            stamp.write_u8(0);
        }
        #[cfg(feature = "inspector")]
        self.bosses_stamp(game, &mut stamp);
        let stamp = stamp.finish();
        if let Some((made_of, bosses)) = self.home.known.listed.borrow().get(&game)
            && *made_of == stamp
        {
            return Some(bosses.clone());
        }
        let bosses = self.sorted_bosses(game)?;
        let mut kept = self.home.known.listed.borrow_mut();
        kept.insert(game, (stamp, bosses.clone()));
        Some(bosses)
    }

    fn sorted_bosses(&self, game: Game) -> Option<Rc<[Listed]>> {
        // Those in the runs before the others.
        let splits: HashSet<&str> = self.split_names(game).collect();
        let place = |name: &str| {
            let spot = self.boss_spot(game, name)?;
            Some((!splits.contains(spot.name.as_str()), spot.index))
        };
        #[cfg(feature = "inspector")]
        {
            let bosses = match self.bosses(game) {
                inspector::Bosses::Loading => return None,
                inspector::Bosses::Known(bosses) => bosses,
                inspector::Bosses::Unknown => Vec::new(),
            };
            if !bosses.is_empty() {
                let bosses = bosses.into_iter().map(|boss| Listed {
                    name: boss.name,
                    key: Some(boss.key),
                    is_pinned: boss.is_pinned,
                });
                return Some(sorted(bosses.collect(), place));
            }
        }
        let names = veyveytool_core::facts::boss_names(game).into_iter();
        let bosses = names.map(|name| Listed {
            name,
            key: None,
            is_pinned: false,
        });
        Some(sorted(bosses.collect(), place))
    }

    /// The boss that's looked at: the one chosen, or the first.
    pub(in crate::app) fn chosen_boss(&self, game: Game, listed: &[Listed]) -> Option<Listed> {
        let chosen = self.home.bosses.get(&game);
        let found = chosen.and_then(|name| listed.iter().find(|boss| boss.name == *name));
        found.or(listed.first()).cloned()
    }

    pub(in crate::app) fn boss_spot(&self, game: Game, name: &str) -> Option<Spot> {
        let key = (game, name.to_owned());
        if let Some(spot) = self.home.known.spots.borrow().get(&key) {
            return spot.clone();
        }
        let pack = veyveytool_core::maps::library::pack(game.into()).ok();
        let places = pack.iter().flat_map(|pack| pack.places.iter().enumerate());
        let spot = places
            .filter(|(_, place)| place.kind == "boss")
            .filter_map(|(index, place)| Some((distance(&place.name, name)?, index, place)))
            .min_by_key(|(distance, index, _)| (*distance, *index))
            .map(|(_, index, place)| Spot {
                id: place.id.clone(),
                name: place.name.clone(),
                index,
            });
        (self.home.known.spots.borrow_mut()).insert(key, spot.clone());
        spot
    }

    /// The saves to fight a boss from: those tied to its place, and those of
    /// the splits it ends.
    pub(in crate::app) fn saves_before(&self, game: Game, name: &str) -> Vec<(EntryId, String)> {
        let view = &self.saves.view;
        if !self.has_saves_of(game) {
            return Vec::new();
        }
        let spot = self.boss_spot(game, name);
        let is_there = |link: &Link| {
            (spot.as_ref()).is_some_and(|spot| {
                link.kind == "place" && link.game == game_id(game) && link.id == spot.id
            })
        };
        let folders = |entry| view.node(entry).is_some_and(|node| node.is_folder);
        let mut found: Vec<(EntryId, String)> = (view.linked.iter())
            .filter(|linked| is_there(&linked.link) && !folders(linked.entry))
            .map(|linked| (linked.entry, linked.name.clone()))
            .collect();
        let flag = ready::boss_flags(game)
            .filter_map(|(own, _, flag)| Some((distance(&own, name)?, flag)))
            .min_by_key(|(distance, _)| *distance)
            .map(|(_, flag)| flag);
        for run in &self.saves.runs.entries {
            for (at, split) in run.splits.iter().enumerate() {
                let is_it =
                    (flag.is_some() && split.flag == flag && run.game_of(at) == game_id(game))
                        || split.links.iter().any(is_there);
                if is_it {
                    let saves = self.saves.saves_of(&run.key, &split.key).into_iter();
                    found.extend(
                        saves
                            .filter(|save| save.is_here)
                            .map(|save| (save.entry, save.name)),
                    );
                }
            }
        }
        let mut seen = HashSet::new();
        found.retain(|(entry, _)| seen.insert(*entry));
        found
    }

    /// The boss of a split, by its name.
    pub(in crate::app) fn boss_of_split(&self, game: Game, split: &str) -> Option<Listed> {
        (self.known_bosses(game)?.iter())
            .filter_map(|boss| Some((distance(split, &boss.name)?, boss)))
            .min_by_key(|(distance, _)| *distance)
            .map(|(_, boss)| boss.clone())
    }

    /// The recorded fights against a boss, once they are read.
    pub(in crate::app) fn boss_record(&self, game: Game, name: &str) -> Option<&Record> {
        let (_, record) = self.home.known.records.get(&(game, name.to_owned()))?;
        record.as_ref()
    }

    /// Reads the fights against a boss again if there are new ones.
    pub(in crate::app) fn read_record(&mut self, game: Game, name: &str, cx: &mut Context<Self>) {
        let changes = self.snapshot.fights.changes;
        let key = (game, name.to_owned());
        let records = &mut self.home.known.records;
        if records.get(&key).is_some_and(|(read, _)| *read == changes) {
            return;
        }
        let before = records.remove(&key).and_then(|(_, record)| record);
        records.insert(key.clone(), (changes, before));
        let invented = self.mock.is_some();
        cx.spawn(async move |this, cx| {
            let (game, name) = key.clone();
            let read = cx
                .background_executor()
                .spawn(async move { record(game, &name, invented) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match read {
                    Ok(record) => {
                        if let Some(known) = this.home.known.records.get_mut(&key) {
                            known.1 = record;
                        }
                    }
                    Err(error) => this.set_status(format!("Read recorded fights: {error:#}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Puts the player at a boss, with a save or by going there, and opens its
    /// page.
    pub(super) fn practise_boss(
        &mut self,
        game: Game,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.go_to_game(game, window, cx) {
            return;
        }
        let save = self.saves_before(game, name).into_iter().next();
        let spot = self.boss_spot(game, name);
        if let Some((save, _)) = save.filter(|_| self.saves.has_file()) {
            self.action(Action::Saves(saves::SavesAction::Load(save)), window, cx);
        } else if let Some(spot) = spot.filter(|_| self.ready()) {
            self.action(
                Action::Map(map::MapAction::Warp(game, spot.index)),
                window,
                cx,
            );
        }
        let bosses = self.known_bosses(game);
        let boss = (bosses.iter().flat_map(|bosses| bosses.iter())).find(|boss| boss.name == name);
        let key = boss.and_then(|boss| boss.key.clone());
        self.open_boss(game, &key.unwrap_or_default(), name, window, cx);
    }

    /// Opens the page of a boss, or its place on the map if there's none.
    pub(in crate::app) fn open_boss(
        &mut self,
        game: Game,
        key: &str,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "inspector")]
        if !key.is_empty() && inspector::title_of(game).is_some() {
            self.show_boss(game, key, window, cx);
            return;
        }
        #[cfg(not(feature = "inspector"))]
        let _ = key;
        if let Some(spot) = self.boss_spot(game, name) {
            let id = format!("place|{}|{}", game_id(game), spot.id);
            self.open_link(&id, window, cx);
        }
    }

    /// Remembers the boss that was open last.
    pub(in crate::app) fn remember_boss(&mut self, cx: &mut Context<Self>) {
        #[cfg(feature = "inspector")]
        if let Some((game, key, name)) = self.last_enemy() {
            let boss = Thing::Boss {
                game: game_id(game).to_owned(),
                key,
                name,
            };
            // Being looked at Home isn't another use of it.
            let is_known = (self.home.recent.iter()).any(|used| used.thing == boss);
            let is_last = (self.home.recent.iter())
                .find(|used| matches!(used.thing, Thing::Boss { .. }))
                .is_some_and(|used| used.thing == boss);
            if !(is_known && is_last) {
                self.used(boss, cx);
            }
        }
        #[cfg(not(feature = "inspector"))]
        let _ = cx;
    }
}

fn record(game: Game, name: &str, invented: bool) -> anyhow::Result<Option<Record>> {
    let Some(fights) = fights::store(invented)? else {
        return Ok(None);
    };
    let game = game_id(game);
    let bosses = fights.bosses(game)?;
    let nearest = (bosses.iter())
        .filter_map(|boss| Some((distance(&boss.name, name)?, boss)))
        .min_by_key(|(distance, _)| *distance);
    let Some((_, boss)) = nearest else {
        return Ok(None);
    };
    let attempts = fights.attempts(game, &boss.key)?;
    let summaries = summary::summarize(&attempts, &fights.categories()?)?;
    Ok(Some(Record::of(&summaries)))
}

#[cfg(test)]
mod tests {
    use super::{Game, Listed, Record, distance, fights, game_id, matching, record, sorted};

    fn boss(name: &str, is_pinned: bool) -> Listed {
        Listed {
            name: name.into(),
            key: None,
            is_pinned,
        }
    }

    #[test]
    fn pinned_bosses_come_first_and_the_rest_is_in_the_order_of_the_map() {
        let bosses = vec![
            boss("Margit", false),
            boss("Godrick", true),
            boss("Rennala", false),
        ];
        let names = |filter| -> Vec<String> {
            let place = |name: &str| {
                let at = ["Rennala", "Margit"].iter().position(|own| *own == name);
                at.map(|at| (false, at))
            };
            let found = matching(sorted(bosses.clone(), place), filter);
            found.iter().map(|boss| boss.name.clone()).collect()
        };
        assert_eq!(names(""), ["Godrick", "Rennala", "Margit"]);
        assert_eq!(names(" "), ["Godrick", "Rennala", "Margit"]);
        assert_eq!(names("renn"), ["Rennala"]);
    }

    #[test]
    fn a_boss_is_found_by_a_shorter_name_but_not_by_a_part_of_another_one() {
        let same = |own, boss| distance(own, boss).is_some();
        assert_eq!(distance("Elden Beast", "elden beast"), Some(0));
        assert!(same("Rennala, Queen of the Full Moon", "Rennala"));
        assert!(same("Ornstein and Smough", "Smough"));
        assert!(same("Bell Gargoyles", "Bell Gargoyle"));
        assert!(same("Commander Niall", "Commander Niall/O'Neill"));
        assert!(same("Morgott, the Omen King", "Morgott (Dead)"));
        assert!(!same("Margit, the Fell Omen", "Omen"));
        assert!(!same("Omenkiller", "Omen"));
        assert!(!same("Anything", " (Dead)"));
        let near = distance("Crystalian (Ringblade)", "Crystalian");
        assert!(near < distance("Crystalian Duo (Spear & Staff)", "Crystalian"));
    }

    #[test]
    fn a_record_without_a_kill_says_how_close_it_was() {
        assert_eq!(Record::of(&[]), Record::default());
        let game = Game::EldenRing;
        let bosses = |fights: &veyveytool_storage::Fights| fights.bosses(game_id(game)).unwrap();
        let fights = fights::store(true).unwrap().unwrap();
        let name = bosses(fights)[0].name.clone();
        let found = record(game, &name, true).unwrap().unwrap();
        assert!(found.attempts >= found.kills);
        assert!(found.kills == 0 || found.fewest_hits.is_some());
        assert_eq!(record(game, "Nobody", true).unwrap(), None);
    }
}
