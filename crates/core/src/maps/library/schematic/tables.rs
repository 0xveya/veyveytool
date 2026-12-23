//! Materialize one game's compiled schematic in the editable map format.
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
    sha256: &'static str,
}

struct LayerRow {
    area: &'static str,
    floor: Option<&'static str>,
    name: &'static str,
    center: Option<Point>,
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
    floor: Option<&'static str>,
    offset: Point,
    destination: Option<&'static str>,
}

struct RouteRow {
    id: &'static str,
    kind: &'static str,
    from: &'static str,
    from_xyz: Option<Point>,
    to: &'static str,
    to_xyz: Option<Point>,
    one_way: bool,
    via: &'static [Point],
    requirements: &'static [&'static str],
}

fn position(space: &str, coordinates: Point) -> Position {
    Position {
        space_id: space.into(),
        coordinates,
        accuracy: Accuracy::Schematic,
    }
}

fn endpoint(id: &str, xyz: Option<Point>) -> RouteEndpoint {
    match xyz {
        Some(coords) => RouteEndpoint::Position {
            position: position(id, coords),
        },
        None => RouteEndpoint::Place {
            place_id: id.into(),
        },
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
        let area = row.area;
        let (id, evidence) = match (row.floor, row.center) {
            (Some(floor), None) => (
                format!("{area}:{floor}"),
                evidence(&format!("{area}/zones/{floor}")),
            ),
            (None, Some(center)) => {
                spaces.push(CoordinateSpace {
                    id: area.into(),
                    kind: SpaceKind::Schematic,
                    map_id: None,
                    origin: Some(position("world", center)),
                });
                (area.to_owned(), evidence(area))
            }
            _ => anyhow::bail!("Expected either a floor or an area center in {area}"),
        };
        let mut geometry = Vec::new();
        while let Some(shape) = shapes.next_if(|shape| shape.layer == id) {
            geometry.push(Geometry {
                kind: shape.kind.into(),
                points: shape.points.to_vec(),
            });
        }
        layers.push(Layer {
            id,
            name: row.name.into(),
            space_id: area.into(),
            floor_id: row.floor.map(String::from),
            geometry,
            asset: None,
            evidence,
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
            floor_id: row.floor.map(String::from),
            positions: vec![position(row.area, row.offset)],
            bindings: Vec::new(),
            evidence: evidence(row.id),
            warp: row.destination.map(|id| warp::WarpTarget::Catalog {
                destination_id: id.into(),
            }),
        })
        .collect();
    let routes = rows
        .routes
        .iter()
        .map(|row| Route {
            id: row.id.into(),
            kind: row.kind.into(),
            from: endpoint(row.from, row.from_xyz),
            to: endpoint(row.to, row.to_xyz),
            one_way: row.one_way,
            via: row.via.iter().map(|&xyz| position("world", xyz)).collect(),
            requirements: row.requirements.iter().map(|&id| id.into()).collect(),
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
            sha256: Some(source.sha256.into()),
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
