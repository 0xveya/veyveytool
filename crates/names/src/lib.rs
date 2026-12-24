//! Readable names for the IDs FromSoftware games use: character models
//! (`c2500` → "Hollow") and maps (`m10_01_00_00` → "Undead Burg / Undead
//! Parish").
//!
//! The tables are Smithbox's community alias lists (GPL-3.0), bundled at
//! build time.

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
}

macro_rules! table {
    ($game:literal, $kind:literal) => {
        include_str!(concat!("../data/", $game, "/", $kind, ".tsv"))
    };
}

/// `id<TAB>name` rows, ids lowercase and sorted.
fn characters(game: Game) -> &'static str {
    match game {
        Game::DarkSoulsRemastered => table!("ds1r", "characters"),
        Game::DarkSouls2Scholar => table!("ds2s", "characters"),
        Game::DarkSouls3 => table!("ds3", "characters"),
        Game::EldenRing => table!("er", "characters"),
    }
}

/// `id<TAB>name` rows, ids lowercase and sorted.
fn maps(game: Game) -> &'static str {
    match game {
        Game::DarkSoulsRemastered => table!("ds1r", "maps"),
        Game::DarkSouls2Scholar => table!("ds2s", "maps"),
        Game::DarkSouls3 => table!("ds3", "maps"),
        Game::EldenRing => table!("er", "maps"),
    }
}

/// The name `rows` have for `id`.
fn lookup(rows: &'static str, id: &str) -> Option<&'static str> {
    let bytes = rows.as_bytes();
    let (mut from, mut to) = (0, rows.len());
    while from < to {
        // The row in the middle of those left.
        let middle = from + (to - from) / 2;
        let before = bytes[from..middle].iter().rposition(|b| *b == b'\n');
        let start = before.map_or(from, |at| from + at + 1);
        let after = bytes[middle..to].iter().position(|b| *b == b'\n');
        let end = after.map_or(to, |at| middle + at);
        let (found, name) = rows[start..end].split_once('\t')?;
        match found.cmp(id) {
            std::cmp::Ordering::Equal => return Some(name),
            std::cmp::Ordering::Less => from = end + 1,
            std::cmp::Ordering::Greater => to = start,
        }
    }
    None
}

/// Character model name: `character(game, 2500)` → "Hollow".
pub fn character(game: Game, chr: u32) -> Option<&'static str> {
    lookup(characters(game), &format!("c{chr:04}"))
}

/// Map name: `map(game, "m10_01_00_00")` → "Undead Burg / Undead Parish".
/// Falls back to the area's `_00_00` entry for sub-maps.
pub fn map(game: Game, id: &str) -> Option<&'static str> {
    let id = id.to_ascii_lowercase();
    lookup(maps(game), &id).or_else(|| {
        let base = id.get(..6)?;
        lookup(maps(game), &format!("{base}_00_00"))
    })
}

/// Map name for packed `[area, block, region, index]` bytes.
pub fn map_bytes(game: Game, id: [u8; 4]) -> Option<&'static str> {
    let [area, block, region, index] = id;
    map(
        game,
        &format!("m{area:02}_{block:02}_{region:02}_{index:02}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_resolve() {
        let dsr = Game::DarkSoulsRemastered;
        assert_eq!(character(dsr, 2500), Some("Hollow"));
        assert!(character(dsr, 9999).is_none() && character(dsr, 0).is_some());
        let burg = Some("Undead Burg / Undead Parish");
        assert_eq!(map(dsr, "M10_01_00_00"), burg);
        assert_eq!(map_bytes(dsr, [10, 1, 0, 0]), burg);
        assert_eq!(
            map(Game::EldenRing, "m10_00_00_00"),
            Some("Stormveil Castle")
        );
        assert!(map(dsr, "").is_none() && map(dsr, "mäöü_00").is_none());
    }

    #[test]
    fn every_row_is_found() {
        for game in Game::ALL {
            for rows in [characters(game), maps(game)] {
                assert!(rows.lines().count() > 30, "{game:?}");
                for row in rows.lines() {
                    let (id, name) = row.split_once('\t').unwrap();
                    assert_eq!(lookup(rows, id), Some(name), "{game:?} {id}");
                }
            }
        }
    }
}
