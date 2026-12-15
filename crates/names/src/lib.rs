//! Readable names for the IDs FromSoftware games use: character models
//! (`c2500` → "Hollow"), maps (`m10_01_00_00` → "Undead Burg / Undead
//! Parish"), objects/assets, equipment parts and event flags.
//!
//! The tables are Smithbox's community alias lists (GPL-3.0), bundled at
//! build time. The app copies them into its SQLite database
//! ([`DATA_VERSION`] says when to re-seed) and [`install`]s what it reads
//! back, so lookups come from the database; without an installed index
//! (CLI, tests) they fall back to the bundled tables.
use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

/// Bump whenever the bundled tables change so stored copies are re-seeded.
pub const DATA_VERSION: u32 = 1;

/// Where the bundled tables come from (for credits and the database `source`).
pub const SOURCE: &str = "smithbox";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Game {
    /// Dark Souls Remastered (and Prepare to Die, which shares its IDs).
    DarkSoulsRemastered,
    DarkSouls2Scholar,
    DarkSouls3,
    EldenRing,
}

impl Game {
    pub const ALL: [Self; 4] = [
        Self::DarkSoulsRemastered,
        Self::DarkSouls2Scholar,
        Self::DarkSouls3,
        Self::EldenRing,
    ];

    /// Stable short id used in the database.
    pub const fn id(self) -> &'static str {
        match self {
            Self::DarkSoulsRemastered => "ds1r",
            Self::DarkSouls2Scholar => "ds2s",
            Self::DarkSouls3 => "ds3",
            Self::EldenRing => "er",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|g| g.id() == id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// Character models, keyed `c2500`.
    Character,
    /// Maps, keyed `m10_01_00_00`.
    Map,
    /// Objects (`o0105`) or Elden Ring assets (`aeg001_003`).
    Object,
    /// Equipment parts (`wp_a_0100`).
    Part,
    /// Event flags, keyed by their decimal id.
    EventFlag,
}

impl Kind {
    pub const ALL: [Self; 5] = [
        Self::Character,
        Self::Map,
        Self::Object,
        Self::Part,
        Self::EventFlag,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Character => "character",
            Self::Map => "map",
            Self::Object => "object",
            Self::Part => "part",
            Self::EventFlag => "event_flag",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }
}

macro_rules! table {
    ($game:literal, $kind:literal) => {
        include_str!(concat!("../data/", $game, "/", $kind, ".tsv"))
    };
}

/// The raw bundled `id<TAB>name` table, ids lowercase and sorted.
fn bundled_table(game: Game, kind: Kind) -> &'static str {
    use Game::*;
    use Kind::*;
    match (game, kind) {
        (DarkSoulsRemastered, Character) => table!("ds1r", "characters"),
        (DarkSoulsRemastered, Map) => table!("ds1r", "maps"),
        (DarkSoulsRemastered, Object) => table!("ds1r", "objects"),
        (DarkSoulsRemastered, Part) => table!("ds1r", "parts"),
        (DarkSoulsRemastered, EventFlag) => "",
        (DarkSouls2Scholar, Character) => table!("ds2s", "characters"),
        (DarkSouls2Scholar, Map) => table!("ds2s", "maps"),
        (DarkSouls2Scholar, Object) => table!("ds2s", "objects"),
        (DarkSouls2Scholar, Part) => table!("ds2s", "parts"),
        (DarkSouls2Scholar, EventFlag) => table!("ds2s", "event_flags"),
        (DarkSouls3, Character) => table!("ds3", "characters"),
        (DarkSouls3, Map) => table!("ds3", "maps"),
        (DarkSouls3, Object) => table!("ds3", "objects"),
        (DarkSouls3, Part) => table!("ds3", "parts"),
        (DarkSouls3, EventFlag) => table!("ds3", "event_flags"),
        (EldenRing, Character) => table!("er", "characters"),
        (EldenRing, Map) => table!("er", "maps"),
        (EldenRing, Object) => table!("er", "objects"),
        (EldenRing, Part) => table!("er", "parts"),
        (EldenRing, EventFlag) => table!("er", "event_flags"),
    }
}

/// Every bundled `(id, name)` pair for one game and kind.
pub fn bundled(game: Game, kind: Kind) -> impl Iterator<Item = (&'static str, &'static str)> {
    bundled_table(game, kind)
        .lines()
        .filter_map(|line| line.split_once('\t'))
}

/// Every bundled row, for seeding a database.
pub fn all_bundled() -> impl Iterator<Item = (Game, Kind, &'static str, &'static str)> {
    Game::ALL.into_iter().flat_map(|game| {
        Kind::ALL
            .into_iter()
            .flat_map(move |kind| bundled(game, kind).map(move |(id, name)| (game, kind, id, name)))
    })
}

/// A lookup index of names, built from database rows or the bundled tables.
#[derive(Default, Debug)]
pub struct Names {
    map: HashMap<(Game, Kind), HashMap<Box<str>, Box<str>>>,
}

impl Names {
    pub fn insert(&mut self, game: Game, kind: Kind, id: &str, name: &str) {
        self.map
            .entry((game, kind))
            .or_default()
            .insert(id.to_ascii_lowercase().into(), name.into());
    }

    pub fn get(&self, game: Game, kind: Kind, id: &str) -> Option<&str> {
        let table = self.map.get(&(game, kind))?;
        match table.get(id) {
            Some(name) => Some(name),
            None => table.get(id.to_ascii_lowercase().as_str()).map(|n| &**n),
        }
    }

    pub fn len(&self) -> usize {
        self.map.values().map(HashMap::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn from_bundled() -> Self {
        let mut names = Self::default();
        for (game, kind, id, name) in all_bundled() {
            names.insert(game, kind, id, name);
        }
        names
    }
}

fn installed() -> &'static RwLock<Option<Arc<Names>>> {
    static INSTALLED: OnceLock<RwLock<Option<Arc<Names>>>> = OnceLock::new();
    INSTALLED.get_or_init(|| RwLock::new(None))
}

fn bundled_index() -> &'static Names {
    static BUNDLED: OnceLock<Names> = OnceLock::new();
    BUNDLED.get_or_init(Names::from_bundled)
}

/// Use this index (read from the database) for every lookup from now on.
pub fn install(names: Names) {
    *installed().write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(names));
}

/// The readable name for an id, from the installed database index or else
/// the bundled tables.
pub fn lookup(game: Game, kind: Kind, id: &str) -> Option<String> {
    let guard = installed().read().unwrap_or_else(|e| e.into_inner());
    if let Some(names) = guard.as_ref() {
        return names.get(game, kind, id).map(str::to_owned);
    }
    drop(guard);
    bundled_index().get(game, kind, id).map(str::to_owned)
}

/// Character model name: `character(game, 2500)` → "Hollow".
pub fn character(game: Game, chr: u32) -> Option<String> {
    lookup(game, Kind::Character, &format!("c{chr:04}"))
}

/// Map name: `map(game, "m10_01_00_00")` → "Undead Burg / Undead Parish".
/// Falls back to the area's `_00_00` entry for sub-maps.
pub fn map(game: Game, id: &str) -> Option<String> {
    lookup(game, Kind::Map, id).or_else(|| {
        let base = id.get(..6)?;
        lookup(game, Kind::Map, &format!("{base}_00_00"))
    })
}

/// Map name for packed `[area, block, region, index]` bytes.
pub fn map_bytes(game: Game, id: [u8; 4]) -> Option<String> {
    map(
        game,
        &format!("m{:02}_{:02}_{:02}_{:02}", id[0], id[1], id[2], id[3]),
    )
}

/// Event flag name.
pub fn event_flag(game: Game, flag: u32) -> Option<String> {
    lookup(game, Kind::EventFlag, &flag.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_names_resolve() {
        assert_eq!(
            character(Game::DarkSoulsRemastered, 2500).as_deref(),
            Some("Hollow")
        );
        assert_eq!(
            map(Game::DarkSoulsRemastered, "m10_01_00_00").as_deref(),
            Some("Undead Burg / Undead Parish")
        );
        assert_eq!(
            map(Game::EldenRing, "m10_00_00_00").as_deref(),
            Some("Stormveil Castle")
        );
        assert!(character(Game::DarkSoulsRemastered, 9999).is_none());
        for game in Game::ALL {
            assert!(bundled(game, Kind::Character).count() > 100, "{game:?}");
            assert!(bundled(game, Kind::Map).count() > 30, "{game:?}");
        }
    }

    #[test]
    fn ids_round_trip() {
        for game in Game::ALL {
            assert_eq!(Game::from_id(game.id()), Some(game));
        }
        for kind in Kind::ALL {
            assert_eq!(Kind::from_id(kind.id()), Some(kind));
        }
    }

    #[test]
    fn installed_index_wins() {
        let mut names = Names::default();
        names.insert(Game::DarkSouls3, Kind::Character, "C9998", "Test Knight");
        assert_eq!(
            names.get(Game::DarkSouls3, Kind::Character, "c9998"),
            Some("Test Knight")
        );
        assert_eq!(
            names.get(Game::DarkSouls3, Kind::Character, "C9998"),
            Some("Test Knight")
        );
    }
}
