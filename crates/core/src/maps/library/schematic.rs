//! The 2D maps of `data/maps/tables`, which `examples/build_maps.rs` makes
//! from the games' files and the travel catalog.
use crate::maps::{Area, GameEdition, MapPack, MarkerIcon, Place, Route};
use anyhow::{Context, Result};
use veyveytool_map_macros::schematic;

type Point = [f64; 3];

struct Tables {
    id: &'static str,
    layers: &'static [LayerRow],
    geometry: &'static [GeometryRow],
    places: &'static [PlaceRow],
    routes: &'static [RouteRow],
}

struct LayerRow {
    area: &'static str,
    name: &'static str,
    center: Point,
}

struct GeometryRow {
    layer: &'static str,
    kind: &'static str,
    points: &'static [Point],
}

struct PlaceRow {
    id: &'static str,
    kind: &'static str,
    name: &'static str,
    area: &'static str,
    offset: Point,
    destination: &'static str,
}

struct RouteRow {
    from: &'static str,
    to: &'static str,
}

pub(super) fn pack(game: GameEdition) -> Result<MapPack> {
    let rows = match game {
        GameEdition::DarkSoulsRemastered => schematic!("ds1"),
        GameEdition::DarkSouls2Scholar => schematic!("ds2"),
        GameEdition::DarkSouls3 => schematic!("ds3"),
        GameEdition::Bloodborne => schematic!("bloodborne"),
        GameEdition::EldenRing => schematic!("elden-ring"),
    };
    let mut shapes = rows.geometry.iter().peekable();
    let areas = rows
        .layers
        .iter()
        .map(|row| {
            let shape = shapes
                .next_if(|shape| shape.layer == row.area && shape.kind == "outline")
                .with_context(|| format!("{} has no outline", row.area))?;
            Ok(Area {
                id: row.area.into(),
                name: row.name.into(),
                center: row.center,
                outline: shape.points.to_vec(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    if let Some(shape) = shapes.next() {
        anyhow::bail!("Unknown or out-of-order geometry for {}", shape.layer);
    }
    let places = rows
        .places
        .iter()
        .map(|row| Place {
            id: row.id.into(),
            name: row.name.into(),
            kind: row.kind.into(),
            icon: MarkerIcon::for_place(game, row.kind),
            area_id: row.area.into(),
            offset: row.offset,
            destination_id: row.destination.into(),
        })
        .collect();
    let routes = rows
        .routes
        .iter()
        .map(|row| Route {
            from: row.from.into(),
            to: row.to.into(),
        })
        .collect();
    Ok(MapPack {
        id: format!("native:{}", rows.id),
        game,
        areas,
        places,
        routes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::warp;
    use std::collections::BTreeSet;

    #[test]
    fn every_destination_is_on_the_map_once() {
        for game in GameEdition::ALL {
            let pack = pack(game).unwrap();
            let mut on_map: Vec<_> = pack.places.iter().map(|p| &p.destination_id).collect();
            let destinations = warp::destinations(game);
            let mut destinations: Vec<_> = destinations.iter().map(|d| &d.id).collect();
            on_map.sort();
            destinations.sort();
            assert_eq!(on_map, destinations, "{game:?}");
        }
    }

    #[test]
    fn the_tables_refer_to_each_other_correctly() {
        for game in GameEdition::ALL {
            let pack = pack(game).unwrap();
            let areas: BTreeSet<_> = pack.areas.iter().map(|a| &a.id).collect();
            let places: BTreeSet<_> = pack.places.iter().map(|p| &p.id).collect();
            assert_eq!(areas.len(), pack.areas.len(), "{game:?}: duplicate area");
            assert_eq!(places.len(), pack.places.len(), "{game:?}: duplicate place");
            assert!(pack.places.iter().all(|p| areas.contains(&p.area_id)));
            assert!(pack.areas.iter().all(|a| a.outline.len() >= 3));
            for route in &pack.routes {
                assert!(places.contains(&route.from) && places.contains(&route.to));
            }
        }
    }

    #[test]
    fn every_place_lies_in_its_area_with_room_to_click_it() {
        for game in GameEdition::ALL {
            let pack = pack(game).unwrap();
            for area in &pack.areas {
                let outline: Vec<_> = area.outline.iter().map(|p| [p[0], p[2]]).collect();
                let places: Vec<_> = pack
                    .places
                    .iter()
                    .filter(|place| place.area_id == area.id)
                    .map(|place| (&place.id, [place.offset[0], place.offset[2]]))
                    .collect();
                for (index, (id, [x, z])) in places.iter().enumerate() {
                    // The outlines are convex and counterclockwise.
                    let next = outline.iter().cycle().skip(1);
                    assert!(
                        outline.iter().zip(next).all(|(a, b)| {
                            (b[0] - a[0]) * (z - a[1]) >= (b[1] - a[1]) * (x - a[0])
                        }),
                        "{game:?}: {id} is outside {}",
                        area.id
                    );
                    for (other, at) in &places[..index] {
                        let apart = (x - at[0]).hypot(z - at[1]);
                        assert!(apart > 8.0, "{game:?}: {id} covers {other}");
                    }
                }
            }
        }
    }
}
