//! One position with a name, and how other tools save theirs.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use veyveytool_game::position::Position;
use veyveytool_games::{
    Game, darksouls1 as ds1, darksouls2 as ds2, darksouls3 as ds3, eldenring as er,
};

/// A position, the way TarnishedTool and SilkySouls3 write their custom warps.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Place {
    pub name: String,
    #[serde(default)]
    pub main_area: String,
    pub position: Spot,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Spot {
    block_id: u32,
    angle: f32,
    /// Which version of its area it's in (Dark Souls III).
    #[serde(default, skip_serializing)]
    ceremony_id: i64,
    coords: Coords,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Coords {
    x: f32,
    y: f32,
    z: f32,
}

impl From<Position> for Spot {
    fn from(position: Position) -> Self {
        let [x, y, z] = position.at;
        Self {
            block_id: position.block,
            angle: position.angle,
            ceremony_id: 0,
            coords: Coords { x, y, z },
        }
    }
}

/// What the area of a map block is called.
fn area(game: Game, block: u32) -> String {
    if let Some(area) = (game == Game::DarkSouls3)
        .then(|| ds3::travel::area(block))
        .flatten()
    {
        return area.into();
    }
    let id = block.to_be_bytes();
    let names = match game {
        Game::DarkSouls1 => veyveytool_names::Game::DarkSoulsRemastered,
        Game::DarkSouls2 => veyveytool_names::Game::DarkSouls2Scholar,
        Game::DarkSouls3 => veyveytool_names::Game::DarkSouls3,
        Game::EldenRing | Game::Bloodborne => veyveytool_names::Game::EldenRing,
    };
    let [area, block, region, index] = id;
    veyveytool_names::map_bytes(names, id).map_or_else(
        || format!("m{area:02}_{block:02}_{region:02}_{index:02}"),
        str::to_owned,
    )
}

impl Place {
    pub(super) fn new(game: Game, name: String, position: Position) -> Self {
        Self {
            name,
            main_area: area(game, position.block),
            position: position.into(),
        }
    }

    /// Where the player stands in the attached game.
    pub(super) fn here(game: Game) -> Result<Position> {
        match game {
            Game::DarkSouls1 => ds1::travel::here(),
            Game::DarkSouls2 => ds2::player::here(),
            Game::DarkSouls3 => ds3::player::here(),
            Game::EldenRing => er::player::here(),
            Game::Bloodborne => anyhow::bail!("{game} has no positions"),
        }
    }

    pub(super) fn go(&self, game: Game) -> Result<()> {
        let to = self.position()?;
        match game {
            Game::DarkSouls1 => ds1::travel::go_to(to),
            Game::DarkSouls2 => ds2::player::go_to(to),
            Game::DarkSouls3 => ds3::player::go_to(to),
            Game::EldenRing => er::player::go_to(to),
            Game::Bloodborne => anyhow::bail!("{game} has no positions"),
        }
    }

    pub(super) fn position(&self) -> Result<Position> {
        let Spot {
            block_id, coords, ..
        } = self.position;
        let position = Position {
            block: block_id,
            at: [coords.x, coords.y, coords.z],
            angle: self.position.angle,
        };
        position.check()
    }

    /// Whether the game can bring someone there, with its area named.
    pub(super) fn known(mut self, game: Game) -> Result<Self> {
        /// Its map is the one of the Cemetery of Ash.
        const UNTENDED_GRAVES: i64 = 40_000_010;
        let name = &self.name;
        (self.position()).with_context(|| format!("{name} has no position"))?;
        let ceremony = std::mem::take(&mut self.position.ceremony_id);
        ensure!(
            ceremony != UNTENDED_GRAVES,
            "{name} is in the Untended Graves"
        );
        self.main_area = self.main_area.trim().into();
        if self.main_area.is_empty() {
            self.main_area = area(game, self.position.block_id);
        }
        Ok(self)
    }
}

/// SilkySouls2's custom warps. Some kinds have no position.
#[derive(Deserialize)]
struct Silky2 {
    #[serde(default)]
    area: String,
    name: String,
    #[serde(rename = "mapId", default)]
    map: u32,
    #[serde(default)]
    pos: Vec<f32>,
    #[serde(default)]
    quat: Vec<f32>,
}

impl From<Silky2> for Place {
    fn from(from: Silky2) -> Self {
        let position = match (&from.pos[..], &from.quat[..]) {
            // Characters stand upright, so they only turn around one axis.
            ([x, y, z, ..], [_, turned, _, w]) => Position {
                block: from.map,
                at: [*x, *y, *z],
                angle: 2. * turned.atan2(*w),
            },
            _ => Position::default(),
        };
        Self {
            name: from.name,
            main_area: from.area,
            position: position.into(),
        }
    }
}

/// The custom warps of TarnishedTool or SilkySouls, or the positions of
/// ERTool.
pub(super) fn parse(game: Game, text: &str) -> Result<Vec<Place>> {
    ensure!(text.len() <= super::MAX_IMPORT, "The file is over 4 MiB");
    let text = text.trim_start_matches('\u{feff}').trim();
    ensure!(!text.is_empty(), "Nothing to import");
    if text.starts_with('{') {
        // By area.
        let areas: BTreeMap<String, Vec<Place>> =
            serde_json::from_str(text).context("Not a list of positions")?;
        return Ok(areas.into_values().flatten().collect());
    }
    if text.starts_with('[') {
        if game == Game::DarkSouls2
            && let Ok(all) = serde_json::from_str::<Vec<Silky2>>(text)
        {
            return Ok(all.into_iter().map(Place::from).collect());
        }
        return serde_json::from_str(text).context("Not a list of positions");
    }
    let places: Vec<_> = text.lines().filter_map(ertool).collect();
    ensure!(
        game == Game::EldenRing && !places.is_empty(),
        "Not a list of positions"
    );
    Ok(places)
}

/// A line of its `saved_positions.txt`: `x,y,z,angle,map,name`.
fn ertool(line: &str) -> Option<Place> {
    let mut parts = line.trim().splitn(6, ',');
    let mut number = || parts.next()?.trim().parse::<f32>().ok();
    let (at, angle) = ([number()?, number()?, number()?], number()?);
    let block = parts.next()?.trim().parse().ok()?;
    let position = Position { block, at, angle };
    Some(Place {
        name: parts.next()?.into(),
        main_area: String::new(),
        position: position.into(),
    })
}

/// The way TarnishedTool and SilkySouls3 write them: by area.
pub(super) fn export(places: &[Place]) -> Result<String> {
    let mut areas: BTreeMap<&str, Vec<&Place>> = BTreeMap::new();
    for place in places {
        areas.entry(&place.main_area).or_default().push(place);
    }
    Ok(serde_json::to_string_pretty(&areas)?)
}
