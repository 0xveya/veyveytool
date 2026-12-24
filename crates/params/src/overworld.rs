//! What Elden Ring's own map knows: where dungeons and graces lie.
use super::{Param, f32_at, matches_param_name};
use anyhow::{Context, Result};
use veyveytool_formats::bnd;

/// A point in one of the game's map files.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapPoint {
    /// Area, and the two grid numbers: `[10, 0, 0]` for `m10_00_00_00`.
    pub map: [u8; 3],
    pub position: [f32; 3],
}

/// Ties a point of a dungeon to one in an overworld tile
/// (`WorldMapLegacyConvParam`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverworldLink {
    pub from: MapPoint,
    pub to: MapPoint,
}

/// A Site of Grace (`BonfireWarpParam`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grace {
    /// The entity ID, which the travel catalog also uses.
    pub entity: u32,
    pub point: MapPoint,
}

/// Both tables of a decrypted regulation.
pub struct Overworld {
    pub links: Vec<OverworldLink>,
    pub graces: Vec<Grace>,
}

impl Overworld {
    pub fn read(regulation: &[u8]) -> Result<Self> {
        Ok(Self {
            links: rows(regulation, "WorldMapLegacyConvParam", |row| {
                Some(OverworldLink {
                    from: point(row, 0x04)?,
                    to: point(row, 0x14)?,
                })
            })?,
            graces: rows(regulation, "BonfireWarpParam", |row| {
                Some(Grace {
                    entity: u32::from_le_bytes(row.get(0x08..0x0c)?.try_into().ok()?),
                    point: point(row, 0x20)?,
                })
            })?,
        })
    }
}

/// Three map numbers, a byte of padding and three coordinates.
fn point(row: &[u8], at: usize) -> Option<MapPoint> {
    Some(MapPoint {
        map: row.get(at..at + 3)?.try_into().ok()?,
        position: [
            f32_at(row, at + 4)?,
            f32_at(row, at + 8)?,
            f32_at(row, at + 12)?,
        ],
    })
}

fn rows<T>(regulation: &[u8], name: &str, read: impl Fn(&[u8]) -> Option<T>) -> Result<Vec<T>> {
    let table = bnd::with_entries(regulation, |entries| {
        let file = format!("{name}.param");
        let entry = entries
            .iter()
            .find(|entry| matches_param_name(entry, file.as_bytes(), name.as_bytes()))
            .with_context(|| format!("no {name} in the parameters"))?;
        Param::parse_inner(entry.data_vec()?, false)
    })?;
    table
        .ids()
        .iter()
        .map(|id| {
            table
                .row(*id)
                .and_then(&read)
                .with_context(|| format!("{name} row {id} is too short"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_is_three_map_numbers_and_three_floats() {
        let mut row = vec![9, 60, 42, 36, 0];
        for value in [1.5_f32, -2.0, 0.25] {
            row.extend(value.to_le_bytes());
        }
        let expected = MapPoint {
            map: [60, 42, 36],
            position: [1.5, -2.0, 0.25],
        };
        assert_eq!(point(&row, 1), Some(expected));
        assert_eq!(point(&row, 2), None, "the row ends inside the last float");
    }
}
