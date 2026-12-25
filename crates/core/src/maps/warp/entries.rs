//! Every catalog destination of a game, with the resource behind it.
use super::{Destination, DestinationKind, NativeFrame, Orientation};
use crate::library::Library;
use crate::maps::{GameEdition, MarkerIcon, ProgressState, tracking::StatusBinding};
use veyveytool_games::{bloodborne, darksouls1, darksouls2, darksouls3, eldenring};

pub(super) struct Entry {
    pub destination: Destination,
    pub library: Library,
    /// Position in `library`.
    pub index: usize,
    /// Position in the game's own table.
    pub resource: usize,
}

/// What a game's table says about a destination.
struct Place {
    id: String,
    name: &'static str,
    frame: NativeFrame,
    /// Where exactly to land, when the table has it.
    landing: Option<([f32; 3], Orientation)>,
    /// Where it is, if it isn't landed at.
    at: Option<[f32; 3]>,
    map: Option<[u8; 4]>,
    automatic: Option<StatusBinding>,
}

impl Place {
    fn entry(self, game: GameEdition, library: Library, index: usize, resource: usize) -> Entry {
        let (kind, icon) = if library == Library::Bosses {
            (DestinationKind::Boss, "boss")
        } else {
            (DestinationKind::Checkpoint, "checkpoint")
        };
        let (landing, orientation) = self.landing.unzip();
        let coordinates = landing.or(self.at);
        Entry {
            destination: Destination {
                id: self.id,
                game,
                name: self.name.into(),
                kind,
                frame: self.frame,
                coordinates: coordinates.map(|p| p.map(f64::from)),
                orientation,
                icon: MarkerIcon::for_place(game, icon),
                automatic: self.automatic,
                map: self.map,
            },
            library,
            index,
            resource,
        }
    }
}

/// Bosses first, then checkpoints; Dark Souls keeps them in one table.
pub(super) fn entries(game: GameEdition) -> Vec<Entry> {
    let (bosses, checkpoints): (Vec<Place>, Vec<Place>) = match game {
        GameEdition::DarkSoulsRemastered => return dark_souls(),
        GameEdition::DarkSouls2Scholar => dark_souls_2(),
        GameEdition::DarkSouls3 => dark_souls_3(),
        GameEdition::Bloodborne => bloodborne(),
        GameEdition::EldenRing => elden_ring(),
    };
    let list = |library: Library, places: Vec<Place>| {
        places
            .into_iter()
            .enumerate()
            .map(move |(i, place)| place.entry(game, library, i, i))
    };
    list(Library::Bosses, bosses)
        .chain(list(Library::Checkpoints, checkpoints))
        .collect()
}

fn dark_souls() -> Vec<Entry> {
    let (mut bosses, mut checkpoints) = (0, 0);
    darksouls1::resources::WARP_LOCATIONS
        .iter()
        .enumerate()
        .map(|(resource, p)| {
            let boss = p.area == "Boss";
            let (library, count) = if boss {
                (Library::Bosses, &mut bosses)
            } else {
                (Library::Checkpoints, &mut checkpoints)
            };
            let index = *count;
            *count += 1;
            let suffix = p.coords.map_or_else(|| "checkpoint".into(), coordinate_key);
            let place = Place {
                id: format!("location:{}:{suffix}", p.bonfire),
                name: p.name,
                frame: checkpoint(p.bonfire.into()),
                landing: p.coords.map(|coords| (coords, yaw(p.angle))),
                at: None,
                map: Some(bonfire_map(p.bonfire)),
                automatic: (boss.then(|| ds1_boss_flag(p.name)).flatten()).map(death_flag),
            };
            place.entry(GameEdition::DarkSoulsRemastered, library, index, resource)
        })
        .collect()
}

fn dark_souls_2() -> (Vec<Place>, Vec<Place>) {
    let bosses = darksouls2::resources::bosses::BOSSES.iter().map(|p| {
        let map = (p.map_id as u32).to_be_bytes();
        let [x, y, z, _] = p.pos;
        Place {
            id: format!("boss:{}", p.death_flag),
            name: p.name,
            frame: NativeFrame::Map { id: map },
            landing: Some((
                [x, y, z],
                Orientation::Quaternion {
                    xyzw: p.quaternion.map(f64::from),
                },
            )),
            at: None,
            map: Some(map),
            automatic: Some(death_flag(p.death_flag)),
        }
    });
    let bonfires = darksouls2::resources::bonfires::BONFIRES.iter().map(|p| {
        let bonfire_id = p.bonfire_id;
        Place {
            id: format!("checkpoint:{bonfire_id}"),
            name: p.name,
            frame: checkpoint(bonfire_id.into()),
            landing: None,
            at: None,
            map: Some((p.map_id as u32).to_be_bytes()),
            automatic: Some(StatusBinding::Ds2Bonfire { bonfire_id }),
        }
    });
    (bosses.collect(), bonfires.collect())
}

fn dark_souls_3() -> (Vec<Place>, Vec<Place>) {
    let bosses = darksouls3::resources::bosses::BOSSES.iter().map(|p| Place {
        id: format!("boss:{}:{}", p.bonfire_id, coordinate_key(p.coords)),
        name: p.name,
        frame: checkpoint(p.bonfire_id.into()),
        landing: Some((p.coords, yaw(p.angle))),
        at: None,
        map: Some(bonfire_map(p.bonfire_id)),
        automatic: Some(death_flag(p.death_flag)),
    });
    let bonfires = darksouls3::resources::bonfires::BONFIRES
        .iter()
        .map(|p| Place {
            id: format!("checkpoint:{}:{}", p.bonfire_id, p.name),
            name: p.name,
            frame: checkpoint(p.bonfire_id.into()),
            landing: None,
            at: None,
            map: Some(bonfire_map(p.bonfire_id)),
            automatic: p.flag.map(checkpoint_flag),
        });
    (bosses.collect(), bonfires.collect())
}

fn bloodborne() -> (Vec<Place>, Vec<Place>) {
    let bosses = bloodborne::resources::bosses::BOSSES.iter().map(|p| Place {
        id: format!("boss:{}", p.death_flag),
        name: p.name,
        frame: checkpoint(p.bonfire_id.into()),
        landing: Some((p.coords, yaw(p.angle))),
        at: None,
        map: None,
        automatic: Some(death_flag(p.death_flag)),
    });
    let lamps = bloodborne::resources::bonfires::BONFIRES
        .iter()
        .map(|p| Place {
            id: format!("checkpoint:{}", p.id),
            name: p.name,
            frame: checkpoint(p.id.into()),
            landing: None,
            at: None,
            map: None,
            automatic: None,
        });
    (bosses.collect(), lamps.collect())
}

fn elden_ring() -> (Vec<Place>, Vec<Place>) {
    let bosses = eldenring::resources::bosses::BOSSES.iter().map(|p| {
        let map = p.block_id.to_be_bytes();
        Place {
            id: format!(
                "boss:{}:{}:{}",
                p.block_id,
                coordinate_key(p.coords),
                p.name
            ),
            name: p.name,
            frame: NativeFrame::Map { id: map },
            landing: Some((p.coords, yaw(p.angle))),
            at: None,
            map: Some(map),
            automatic: p.flags.first().map(|(flag, _)| death_flag(*flag)),
        }
    });
    let graces = eldenring::resources::graces::GRACES.iter().map(|p| Place {
        id: format!("checkpoint:{}", p.grace_entity_id),
        name: p.name,
        frame: checkpoint(p.grace_entity_id as u64),
        landing: None,
        at: Some(p.coords),
        map: Some(p.map),
        automatic: Some(checkpoint_flag(p.flag_id)),
    });
    (bosses.collect(), graces.collect())
}

fn checkpoint_flag(flag_id: u32) -> StatusBinding {
    StatusBinding::EventFlag {
        flag_id,
        when_set: ProgressState::Unlocked,
        when_clear: ProgressState::Locked,
    }
}

fn coordinate_key(p: [f32; 3]) -> String {
    p.map(|x| format!("{:08x}", x.to_bits())).join("-")
}

fn checkpoint(id: u64) -> NativeFrame {
    NativeFrame::Checkpoint { id }
}

fn yaw(angle: f32) -> Orientation {
    Orientation::Yaw {
        radians: angle.into(),
    }
}

/// Bonfire IDs start with the area and block: 1012962 is in m10_01.
fn bonfire_map(id: u32) -> [u8; 4] {
    [(id / 100_000) as u8, ((id / 10_000) % 10) as u8, 0, 0]
}

fn death_flag(flag_id: u32) -> StatusBinding {
    StatusBinding::EventFlag {
        flag_id,
        when_set: ProgressState::Dead,
        when_clear: ProgressState::Alive,
    }
}

/// The flag that says that a boss of Dark Souls Remastered is dead.
pub(crate) fn ds1_boss_flag(name: &str) -> Option<u32> {
    let mut flags = DS1_BOSS_FLAGS.iter();
    flags.find(|(boss, _)| *boss == name).map(|(_, flag)| *flag)
}

/// DSR boss death flags (the event flags SoulSplitter and the community
/// autosplitters use), keyed by the travel catalog's short boss names.
const DS1_BOSS_FLAGS: &[(&str, u32)] = &[
    ("Asylum Demon", 16),
    ("Sanctuary Guardian", 11210000),
    ("Artorias", 11210001),
    ("Bed of Chaos", 10),
    ("Bell Gargoyles", 3),
    ("Butterfly", 11200900),
    ("Capra Demon", 11010902),
    ("Ceaseless", 11410900),
    ("Centipede", 11410901),
    ("Firesage", 11410410),
    ("Four Kings", 13),
    ("Gaping Dragon", 2),
    ("Gwyndolin", 11510900),
    ("Gwyn", 15),
    ("Iron Golem", 11),
    ("Kalameet", 11210004),
    ("Manus", 11210002),
    ("Nito", 7),
    ("Ornstein and Smough", 12),
    ("Pinwheel", 6),
    ("Pricilla", 4),
    ("Quelagg", 9),
    ("Seath", 14),
    ("Sif", 5),
    ("Stray Demon", 11810900),
    ("Taurus Demon", 11010901),
];

#[cfg(test)]
mod tests;
