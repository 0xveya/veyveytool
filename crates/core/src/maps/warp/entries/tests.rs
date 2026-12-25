use super::{DS1_BOSS_FLAGS, Entry, bonfire_map, entries};
use crate::library::{self, Library};
use crate::maps::{GameEdition, tracking::StatusBinding};

fn named<'a>(list: &'a [Entry], library: Library, name: &str) -> &'a Entry {
    list.iter()
        .find(|e| e.library == library && e.destination.name == name)
        .unwrap_or_else(|| panic!("no {name}"))
}

/// Warping runs `library` at `index`, so both have to mean the same place.
#[test]
fn every_entry_points_at_its_own_library_row() {
    for game in GameEdition::ALL {
        let list = entries(game);
        for library in [Library::Bosses, Library::Checkpoints] {
            let rows = library::entries(game.backend(), library);
            let mine: Vec<_> = list.iter().filter(|e| e.library == library).collect();
            assert_eq!(mine.len(), rows.len(), "{game:?} {library:?}");
            for entry in mine {
                let row = &rows[entry.index];
                assert_eq!(row.name, entry.destination.name, "{game:?} {library:?}");
            }
        }
    }
}

#[test]
fn only_places_with_coordinates_have_an_orientation() {
    for game in GameEdition::ALL {
        for entry in entries(game) {
            let d = &entry.destination;
            assert_eq!(
                d.coordinates.is_some(),
                d.orientation.is_some(),
                "{game:?} {}",
                d.id
            );
        }
    }
}

#[test]
fn bonfire_ids_name_their_map() {
    assert_eq!(bonfire_map(1_012_962), [10, 1, 0, 0]);
    assert_eq!(bonfire_map(4_001_950), [40, 0, 0, 0]);
}

#[test]
fn dark_souls_bosses_all_have_a_death_flag() {
    let list = entries(GameEdition::DarkSoulsRemastered);
    let bosses = || list.iter().filter(|e| e.library == Library::Bosses);
    for (name, flag) in DS1_BOSS_FLAGS {
        assert!(
            matches!(
                named(&list, Library::Bosses, name).destination.automatic,
                Some(StatusBinding::EventFlag { flag_id, .. }) if flag_id == *flag
            ),
            "{name}"
        );
    }
    for boss in bosses() {
        assert!(
            boss.destination.automatic.is_some(),
            "{}",
            boss.destination.name
        );
    }
    let bonfire = list.iter().find(|e| e.library == Library::Checkpoints);
    assert!(bonfire.unwrap().destination.automatic.is_none());
}

#[test]
fn every_boss_says_whether_it_is_dead() {
    for game in GameEdition::ALL {
        for boss in (entries(game).iter()).filter(|entry| entry.library == Library::Bosses) {
            let known = boss.destination.automatic.is_some();
            assert!(known, "{game:?}: {}", boss.destination.name);
        }
    }
}
