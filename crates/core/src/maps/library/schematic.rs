//! The 2D maps of `data/maps/tables`, which `examples/build_maps.rs` makes
//! from the games' files and the travel catalog.
use crate::maps::*;
use veyveytool_map_macros::schematic;

type Point = [f64; 3];

struct Tables {
    id: &'static str,
    source: &'static [SourceRow; 1],
    layers: &'static [LayerRow],
    geometry: &'static [GeometryRow],
    places: &'static [PlaceRow],
    routes: &'static [RouteRow],
}

struct SourceRow {
    uri: &'static str,
    observed_on: &'static str,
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
    id: &'static str,
    kind: &'static str,
    from: &'static str,
    to: &'static str,
}

fn position(space: &str, coordinates: Point) -> Position {
    Position {
        space_id: space.into(),
        coordinates,
        accuracy: Accuracy::Schematic,
    }
}

fn endpoint(place_id: &str) -> RouteEndpoint {
    RouteEndpoint::Place {
        place_id: place_id.into(),
    }
}

fn evidence(record: &str) -> Evidence {
    Evidence {
        source_id: "native".into(),
        record: record.into(),
    }
}

pub(super) fn pack(game: GameEdition) -> Result<MapPack> {
    let rows = match game {
        GameEdition::DarkSoulsRemastered => schematic!("ds1"),
        GameEdition::DarkSouls2Scholar => schematic!("ds2"),
        GameEdition::DarkSouls3 => schematic!("ds3"),
        GameEdition::Bloodborne => schematic!("bloodborne"),
        GameEdition::EldenRing => schematic!("elden-ring"),
    };
    let [source] = rows.source;
    let mut spaces = vec![CoordinateSpace {
        id: "world".into(),
        kind: SpaceKind::Schematic,
        map_id: None,
        origin: None,
    }];
    let mut shapes = rows.geometry.iter().peekable();
    let mut layers = Vec::with_capacity(rows.layers.len());
    for row in rows.layers {
        spaces.push(CoordinateSpace {
            id: row.area.into(),
            kind: SpaceKind::Schematic,
            map_id: None,
            origin: Some(position("world", row.center)),
        });
        let mut geometry = Vec::new();
        while let Some(shape) = shapes.next_if(|shape| shape.layer == row.area) {
            geometry.push(Geometry {
                kind: shape.kind.into(),
                points: shape.points.to_vec(),
            });
        }
        layers.push(Layer {
            id: row.area.into(),
            name: row.name.into(),
            space_id: row.area.into(),
            floor_id: None,
            geometry,
            asset: None,
            evidence: evidence(row.area),
        });
    }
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
            floor_id: None,
            positions: vec![position(row.area, row.offset)],
            bindings: Vec::new(),
            evidence: evidence(row.id),
            warp: Some(warp::WarpTarget::Catalog {
                destination_id: row.destination.into(),
            }),
        })
        .collect();
    let routes = rows
        .routes
        .iter()
        .map(|row| Route {
            id: row.id.into(),
            kind: row.kind.into(),
            from: endpoint(row.from),
            to: endpoint(row.to),
            one_way: false,
            via: Vec::new(),
            requirements: Vec::new(),
            evidence: evidence(row.id),
        })
        .collect();
    Ok(MapPack {
        schema_version: SCHEMA_VERSION,
        id: format!("native:{}", rows.id),
        game,
        sources: vec![Source {
            id: "native".into(),
            uri: source.uri.into(),
            observed_on: source.observed_on.into(),
            sha256: None,
            reuse: Reuse::LocalGame,
        }],
        spaces,
        layers,
        places,
        routes,
        surfaces: Vec::new(),
        calibrations: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_destination_is_on_the_map_once() {
        for game in GameEdition::ALL {
            let pack = pack(game).unwrap();
            let mut on_map: Vec<_> = pack
                .places
                .iter()
                .map(|place| match pack.annotation_target(&place.id).unwrap() {
                    AnnotationTarget::Destination { destination_id, .. } => destination_id,
                    other => panic!("{} isn't linked to a destination: {other:?}", place.id),
                })
                .collect();
            let mut destinations: Vec<_> =
                warp::destinations(game).into_iter().map(|d| d.id).collect();
            on_map.sort();
            destinations.sort();
            assert_eq!(on_map, destinations, "{game:?}");
        }
    }
}
