//! `[[Name]]` references in notes that point at map places (bonfires,
//! bosses, NPCs, items on the map) or at the game's item catalog.
//!
//! A prefix picks the game in multi-game notes: `[[DS2: Majula]]`.
use super::{GameEdition, MarkerIcon, PlaceRef, library};
use std::{ops::Range, sync::OnceLock};
use veyveytool_games::Game;

const MAX_LINKS: usize = 256;

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Place {
        game: GameEdition,
        place: PlaceRef,
        name: String,
        kind: String,
        icon: MarkerIcon,
    },
    /// An entry of the game's item catalog (Practice → Items).
    Item {
        game: Game,
        index: usize,
        name: String,
    },
}

impl Target {
    pub fn name(&self) -> &str {
        match self {
            Self::Place { name, .. } | Self::Item { name, .. } => name,
        }
    }
    pub fn game(&self) -> Game {
        match self {
            Self::Place { game, .. } => game.backend(),
            Self::Item { game, .. } => *game,
        }
    }
    pub fn icon(&self) -> MarkerIcon {
        match self {
            Self::Place { icon, .. } => *icon,
            Self::Item { .. } => MarkerIcon::Item,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// Byte range of the whole `[[...]]` in the note.
    pub range: Range<usize>,
    pub text: String,
    pub target: Option<Target>,
}

/// Every `[[...]]` in `text` with its byte range (at most 256).
pub fn parse(text: &str) -> Vec<(Range<usize>, &str)> {
    let mut found = Vec::new();
    let mut rest = 0;
    while let Some(open) = text[rest..].find("[[") {
        let start = rest + open;
        let Some(close) = text[start + 2..].find("]]") else {
            break;
        };
        let inner = &text[start + 2..start + 2 + close];
        let end = start + 2 + close + 2;
        if !inner.trim().is_empty() && !inner.contains('\n') && inner.len() <= 120 {
            found.push((start..end, inner.trim()));
            if found.len() == MAX_LINKS {
                break;
            }
        }
        rest = end;
    }
    found
}

fn game_prefix(query: &str) -> (Option<GameEdition>, &str) {
    if let Some((prefix, rest)) = query.split_once(':') {
        let game = match prefix.trim().to_ascii_lowercase().as_str() {
            "ds1" | "dsr" | "dark-souls-1" => Some(GameEdition::DarkSoulsRemastered),
            "ds2" | "dark-souls-2" => Some(GameEdition::DarkSouls2Scholar),
            "ds3" | "dark-souls-3" => Some(GameEdition::DarkSouls3),
            "bb" | "bloodborne" => Some(GameEdition::Bloodborne),
            "er" | "elden-ring" => Some(GameEdition::EldenRing),
            _ => None,
        };
        if game.is_some() {
            return (game, rest.trim());
        }
    }
    (None, query)
}

fn items(game: Game) -> &'static [String] {
    static ITEMS: [OnceLock<Vec<String>>; 5] = [const { OnceLock::new() }; 5];
    let index = crate::custom::GAMES
        .iter()
        .position(|g| *g == game)
        .unwrap_or_default();
    ITEMS[index].get_or_init(|| {
        crate::library::entries(game, crate::library::Library::Items)
            .into_iter()
            .map(|e| e.name)
            .collect()
    })
}

fn place_target(game: GameEdition, pack: &super::MapPack, place: &super::Place) -> Target {
    Target::Place {
        game,
        place: PlaceRef {
            pack_id: pack.id.clone(),
            place_id: place.id.clone(),
        },
        name: place.name.clone(),
        kind: place.kind.clone(),
        icon: place.icon,
    }
}

/// Resolve one reference against `games` in order: exact place names first,
/// then exact item names, then fuzzy place and item matches (shortest wins).
pub fn resolve(games: &[GameEdition], query: &str) -> Option<Target> {
    let (prefixed, query) = game_prefix(query);
    let games: Vec<GameEdition> = match prefixed {
        Some(game) => vec![game],
        None => games.to_vec(),
    };
    let lower = query.to_lowercase();
    for exact in [true, false] {
        let mut best: Option<(usize, Target)> = None;
        for game in &games {
            if let Ok(pack) = library::schematic(*game) {
                for place in &pack.places {
                    let hit = if exact {
                        place.name.to_lowercase() == lower
                    } else {
                        contains_words(&place.name, query)
                    };
                    // Prefer bosses/bonfires over landmarks sharing a name.
                    let rank = place.name.len()
                        + if matches!(place.kind.as_str(), "boss" | "bonfire" | "item") {
                            0
                        } else {
                            8
                        };
                    if hit && best.as_ref().is_none_or(|(r, _)| rank < *r) {
                        best = Some((rank, place_target(*game, pack, place)));
                    }
                }
            }
            if exact && best.is_some() {
                return best.map(|(_, t)| t);
            }
            let backend = game.backend();
            if backend == Game::Bloodborne {
                continue;
            }
            for (index, name) in items(backend).iter().enumerate() {
                let hit = if exact {
                    name.to_lowercase() == lower
                } else {
                    contains_words(name, query)
                };
                // Map places win over catalog items that merely contain the name
                // (`[[Margit]]` is the boss, not Margit's Shackle).
                let rank = name.len() + 32;
                if hit && best.as_ref().is_none_or(|(r, _)| rank < *r) {
                    best = Some((
                        rank,
                        Target::Item {
                            game: backend,
                            index,
                            name: name.clone(),
                        },
                    ));
                }
            }
        }
        if best.is_some() {
            return best.map(|(_, t)| t);
        }
    }
    None
}

/// Every word of `query` appears in `name` (case and punctuation ignored). Links
/// need this stricter test than search's letter-subsequence matching, or a typo
/// silently links to an unrelated item.
fn contains_words(name: &str, query: &str) -> bool {
    let words = |text: &str| -> String {
        text.chars()
            .flat_map(char::to_lowercase)
            .map(|c| if c.is_alphanumeric() { c } else { ' ' })
            .collect()
    };
    let name = words(name);
    let query = words(query);
    let mut parts = query.split_whitespace().peekable();
    parts.peek().is_some() && parts.all(|word| name.contains(word))
}

/// Parse and resolve every link in `text`.
pub fn links(games: &[GameEdition], text: &str) -> Vec<Link> {
    parse(text)
        .into_iter()
        .map(|(range, inner)| Link {
            range,
            text: inner.to_owned(),
            target: resolve(games, inner),
        })
        .collect()
}

/// Every place and catalog item of `games`, for pickers that filter themselves.
pub fn catalog(games: &[GameEdition]) -> Vec<Target> {
    let mut found = Vec::new();
    for game in games {
        if let Ok(pack) = library::schematic(*game) {
            found.extend(pack.places.iter().map(|p| place_target(*game, pack, p)));
        }
        let backend = game.backend();
        if backend != Game::Bloodborne {
            found.extend(
                items(backend)
                    .iter()
                    .enumerate()
                    .map(|(index, name)| Target::Item {
                        game: backend,
                        index,
                        name: name.clone(),
                    }),
            );
        }
    }
    found
}

/// Places and items whose names fuzzily match `query`, for link pickers.
pub fn suggest(games: &[GameEdition], query: &str, limit: usize) -> Vec<Target> {
    let mut found = Vec::new();
    for game in games {
        if let Ok(pack) = library::schematic(*game) {
            for place in &pack.places {
                if query.trim().is_empty() || contains_words(&place.name, query) {
                    found.push(place_target(*game, pack, place));
                }
            }
        }
        let backend = game.backend();
        if backend != Game::Bloodborne && !query.trim().is_empty() {
            for (index, name) in items(backend).iter().enumerate() {
                if contains_words(name, query) {
                    found.push(Target::Item {
                        game: backend,
                        index,
                        name: name.clone(),
                    });
                }
            }
        }
    }
    found.sort_by_key(|t| (t.name().len(), t.name().to_owned()));
    found.dedup();
    found.truncate(limit);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_resolve_places_items_and_game_prefixes() {
        let text = "Kill [[Asylum Demon]] then [[ds2: Majula]] and grab [[Black Firebomb]]. [[zzzz-none]] [[";
        let games = [GameEdition::DarkSoulsRemastered];
        let found = links(&games, text);
        assert_eq!(found.len(), 4);
        assert_eq!(&text[found[0].range.clone()], "[[Asylum Demon]]");
        assert!(matches!(&found[0].target, Some(Target::Place { kind, .. }) if kind == "boss"));
        assert!(matches!(
            &found[1].target,
            Some(Target::Place {
                game: GameEdition::DarkSouls2Scholar,
                ..
            })
        ));
        assert!(
            matches!(&found[2].target, Some(Target::Item { .. })),
            "{:?}",
            found[2]
        );
        assert!(found[3].target.is_none());
        assert!(!suggest(&games, "firelink", 5).is_empty());
    }

    #[test]
    fn partial_links_need_every_word() {
        let games = [GameEdition::EldenRing];
        let margit = resolve(&games, "Margit");
        assert!(
            matches!(&margit, Some(Target::Place { kind, name, .. }) if kind == "boss" && name.contains("Margit")),
            "{margit:?}"
        );
        assert!(matches!(
            resolve(&games, "Margit's Shackle"),
            Some(Target::Item { .. })
        ));
        // Letters of "boss margit" appear in order in many item names; that is not a link.
        assert!(resolve(&games, "boss:Margit").is_none());
    }
}
