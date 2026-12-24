//! Writes the 2D maps in `data/maps/tables/<game>/` from the installed games'
//! map files and the travel catalogs. `data/maps/README.md` says how.
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use veyveytool_core::maps::GameEdition;
use veyveytool_core::maps::warp::{self, Destination, DestinationKind};
use veyveytool_inspector::map3d::MapFootprint;
use veyveytool_inspector::overworld::{Overworld, OverworldLink};
use veyveytool_inspector::{Catalog, Title, discover};

struct AreaData {
    id: String,
    name: String,
    center: [f64; 3],
    outline: Vec<[f64; 2]>,
    radius: f64,
    places: Vec<PlaceOut>,
}

struct PlaceOut {
    id: String,
    kind: &'static str,
    name: String,
    destination: String,
    offset: [f64; 3],
}

struct RouteOut {
    from: String,
    to: String,
}

fn game_dir_name(game: GameEdition) -> &'static str {
    match game {
        GameEdition::DarkSoulsRemastered => "ds1",
        GameEdition::DarkSouls2Scholar => "ds2",
        GameEdition::DarkSouls3 => "ds3",
        GameEdition::Bloodborne => "bloodborne",
        GameEdition::EldenRing => "elden-ring",
    }
}

fn game_title(game: GameEdition) -> Option<Title> {
    match game {
        GameEdition::DarkSoulsRemastered => Some(Title::DarkSoulsRemastered),
        GameEdition::DarkSouls2Scholar => Some(Title::DarkSouls2Scholar),
        GameEdition::DarkSouls3 => Some(Title::DarkSouls3),
        GameEdition::EldenRing => Some(Title::EldenRing),
        GameEdition::Bloodborne => None,
    }
}

fn slug(text: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_end_matches('-').to_owned()
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn fmt_pt(p: [f64; 3]) -> String {
    format!("[{},{},{}]", round2(p[0]), round2(p[1]), round2(p[2]))
}

fn fmt_pts(pts: &[[f64; 2]]) -> String {
    let mut out = String::from("[");
    for (i, &[x, z]) in pts.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&fmt_pt([x, 0.0, z]));
    }
    out.push(']');
    out
}

/// 2D monotone-chain convex hull over `(x, z)` points.
fn convex_hull(mut pts: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1])));
    pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3);
    if pts.len() < 3 {
        return pts;
    }
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut lower = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Trim extreme skybox/out-of-bounds coordinates using percentiles (5%..95%).
fn trim_outliers(pts: &[[f32; 2]]) -> Vec<[f64; 2]> {
    if pts.len() < 16 {
        return pts
            .iter()
            .map(|&[x, z]| [f64::from(x), f64::from(z)])
            .collect();
    }
    let mut xs: Vec<f64> = pts.iter().map(|p| f64::from(p[0])).collect();
    let mut zs: Vec<f64> = pts.iter().map(|p| f64::from(p[1])).collect();
    xs.sort_by(f64::total_cmp);
    zs.sort_by(f64::total_cmp);
    let lo = pts.len() / 20;
    let hi = pts.len() - 1 - lo;
    let (x_min, x_max) = (xs[lo], xs[hi]);
    let (z_min, z_max) = (zs[lo], zs[hi]);
    let x_pad = (x_max - x_min).max(10.0) * 0.25;
    let z_pad = (z_max - z_min).max(10.0) * 0.25;
    let kept: Vec<[f64; 2]> = pts
        .iter()
        .map(|&[x, z]| [f64::from(x), f64::from(z)])
        .filter(|&[x, z]| {
            x >= x_min - x_pad && x <= x_max + x_pad && z >= z_min - z_pad && z <= z_max + z_pad
        })
        .collect();
    if kept.len() >= 3 {
        kept
    } else {
        pts.iter()
            .map(|&[x, z]| [f64::from(x), f64::from(z)])
            .collect()
    }
}

/// The outline of an area without map files: an octagon of radius `(rx, rz)`.
fn octagon(rx: f64, rz: f64) -> Vec<[f64; 2]> {
    let k = 0.42;
    [
        [-rx * k, -rz],
        [rx * k, -rz],
        [rx, -rz * k],
        [rx, rz * k],
        [rx * k, rz],
        [-rx * k, rz],
        [-rx, rz * k],
        [-rx, -rz * k],
    ]
    .to_vec()
}

/// What an installed game says about its maps.
#[derive(Default)]
struct GameMaps {
    footprints: HashMap<String, MapFootprint>,
    overworld: Option<Overworld>,
}

impl GameMaps {
    /// Reads all maps. One that can't be read stops the build, because its area
    /// would otherwise lose its shape without anyone noticing.
    fn read(title: Title) -> Result<Self> {
        let install = discover()
            .installations
            .into_iter()
            .find(|install| install.edition == title)
            .with_context(|| format!("{} isn't installed", title.label()))?;
        let catalog = Catalog::open(&install.root)?;
        let mut footprints = HashMap::new();
        for info in catalog.maps().iter() {
            // Test maps.
            if info.id.starts_with("m99_") {
                continue;
            }
            let footprint = catalog.map_footprint(&info.id).context(info.id.clone())?;
            if !footprint.points.is_empty() {
                footprints.insert(info.id.clone(), footprint);
            }
        }
        eprintln!(
            "  read {} maps from {}",
            footprints.len(),
            install.root.display()
        );
        let overworld = match title {
            Title::EldenRing => Some(catalog.overworld()?),
            _ => None,
        };
        Ok(Self {
            footprints,
            overworld,
        })
    }

    /// Fills in where the game itself says a destination is. Elden Ring's travel
    /// catalog only has the entity IDs of graces.
    fn locate(&self, destination: &mut Destination) -> Result<()> {
        let (Some(overworld), Some(entity)) =
            (&self.overworld, destination.id.strip_prefix("checkpoint:"))
        else {
            return Ok(());
        };
        let entity: u32 = entity.parse()?;
        let grace = overworld
            .graces
            .iter()
            .find(|grace| grace.entity == entity)
            .with_context(|| format!("{} isn't a grace in the game", destination.name))?;
        let [area, x, z] = grace.point.map;
        destination.map = Some([area, x, z, 0]);
        destination.coordinates = Some(grace.point.position.map(f64::from));
        Ok(())
    }

    /// The space that a map's coordinates are in, and what to add to them to get
    /// there. Maps in one space can share an outline.
    fn space(&self, game: GameEdition, map_id: &str) -> Option<(Space, [f64; 2])> {
        let own = || Some((Space::Map(map_id.to_owned()), [0.0; 2]));
        match game {
            // Lordran is one space, but for the Undead Asylum and the Painted
            // World.
            GameEdition::DarkSoulsRemastered => {
                if map_id.starts_with("m18_01") || map_id.starts_with("m11_00") {
                    own()
                } else {
                    Some((Space::World(0), [0.0; 2]))
                }
            }
            GameEdition::EldenRing => {
                let numbers: Vec<u8> = map_id
                    .strip_prefix('m')?
                    .split('_')
                    .map(|number| number.parse().ok())
                    .collect::<Option<_>>()?;
                let &[area, x, z, version] = numbers.as_slice() else {
                    return None;
                };
                // Distant views of the overworld use tiles two and four times
                // as large. Their last digit says which.
                let scale = f64::from(1_u32 << (version % 10).min(2));
                let (world, offset) = match area {
                    60 | 61 => (
                        area,
                        [x, z].map(|v| ((f64::from(v) + 0.5) * scale - 0.5) * TILE),
                    ),
                    _ => match self.overworld([area, x, z], 0) {
                        Some(found) => found,
                        None => return own(),
                    },
                };
                Some((Space::World(world), offset))
            }
            _ => own(),
        }
    }

    /// The overworld that an Elden Ring map is in and what to add to its
    /// coordinates there. Some dungeons only link to another dungeon.
    fn overworld(&self, map: [u8; 3], depth: u8) -> Option<(u8, [f64; 2])> {
        let [area, x, z] = map;
        if matches!(area, 60 | 61) {
            return Some((area, [f64::from(x) * TILE, f64::from(z) * TILE]));
        }
        if depth > 3 {
            return None;
        }
        let through = |link: &OverworldLink| {
            let (world, offset) = self.overworld(link.to.map, depth + 1)?;
            let shift = [0, 2].map(|axis| {
                f64::from(link.to.position[axis]) - f64::from(link.from.position[axis])
            });
            Some((world, [offset[0] + shift[0], offset[1] + shift[1]]))
        };
        let links = || {
            let links = self.overworld.iter().flat_map(|overworld| &overworld.links);
            links.filter(|link| link.from.map == map)
        };
        links()
            .filter(|link| matches!(link.to.map[0], 60 | 61))
            .find_map(through)
            .or_else(|| links().find_map(through))
    }
}

/// The side of an overworld tile in Elden Ring, in meters.
const TILE: f64 = 256.0;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Space {
    World(u8),
    Map(String),
}

/// An area's outline on the map, and how to get there from the game's
/// coordinates.
struct Shape {
    raw_center: [f64; 2],
    scale: f64,
    outline: Vec<[f64; 2]>,
    radius: f64,
    /// Where the area lies in the game, when it shares a space with others.
    world: Option<(u8, [f64; 2])>,
    /// The space of the outline; `None` for an area without map files.
    space: Option<Space>,
}

fn build_shape(
    game: GameEdition,
    map_ids: &[String],
    maps: &GameMaps,
    place_count: usize,
) -> Shape {
    let mut by_space: BTreeMap<Space, Vec<[f32; 2]>> = BTreeMap::new();
    for id in map_ids {
        let Some((space, offset)) = maps.space(game, id) else {
            continue;
        };
        let points = by_space.entry(space).or_default();
        // Each map loses its own strays: a far-away backdrop of one tile is
        // well inside an area of many.
        points.extend(
            trim_outliers(&maps.footprints[id].points)
                .into_iter()
                .map(|[x, z]| [(x + offset[0]) as f32, (z + offset[1]) as f32]),
        );
    }
    let target_r = (36.0 + (place_count as f64).sqrt() * 14.0).clamp(42.0, 92.0);
    // A catacomb without a link can't be drawn into the area around it.
    let largest = by_space
        .into_iter()
        .max_by_key(|(space, points)| (matches!(space, Space::World(_)), points.len()));
    let hull = largest
        .as_ref()
        .map(|(_, points)| convex_hull(trim_outliers(points)))
        .unwrap_or_default();
    let (Some((space, _)), 3..) = (largest, hull.len()) else {
        return Shape {
            raw_center: [0.0, 0.0],
            scale: 1.0,
            outline: octagon(target_r, target_r * 0.78),
            radius: target_r,
            world: None,
            space: None,
        };
    };
    let bounds = |axis: usize| {
        hull.iter().fold((f64::MAX, f64::MIN), |(low, high), p| {
            (low.min(p[axis]), high.max(p[axis]))
        })
    };
    let ((min_x, max_x), (min_z, max_z)) = (bounds(0), bounds(1));
    let raw_center = [(min_x + max_x) * 0.5, (min_z + max_z) * 0.5];
    let scale = target_r * 2.0 / (max_x - min_x).max(max_z - min_z).max(1.0);
    let outline: Vec<[f64; 2]> = hull
        .into_iter()
        .map(|[x, z]| [(x - raw_center[0]) * scale, (z - raw_center[1]) * scale])
        .collect();
    let radius = outline
        .iter()
        .map(|p| p[0].hypot(p[1]))
        .fold(target_r, f64::max);
    let world = match space {
        Space::World(world) => Some((world, raw_center)),
        Space::Map(_) => None,
    };
    Shape {
        raw_center,
        scale,
        outline,
        radius,
        world,
        space: Some(space),
    }
}

/// How far inside its outline a place stays, so that its pin doesn't touch it.
const EDGE: f64 = 5.0;

/// The point at least [`EDGE`] inside a counterclockwise outline that is closest
/// to `point`, or the outline's middle where it is too narrow for that.
fn inside(outline: &[[f64; 2]], point: [f64; 2]) -> [f64; 2] {
    let depth = |[x, z]: [f64; 2]| {
        outline
            .iter()
            .zip(outline.iter().cycle().skip(1))
            .map(|(a, b)| {
                let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
                (dx * (z - a[1]) - dz * (x - a[0])) / dx.hypot(dz).max(1e-9)
            })
            .fold(f64::MAX, f64::min)
    };
    let count = outline.len() as f64;
    let middle = outline.iter().fold([0.0; 2], |sum, p| {
        [sum[0] + p[0] / count, sum[1] + p[1] / count]
    });
    let edge = EDGE.min(depth(middle) * 0.5);
    // A straight line to the middle only gets deeper in a convex outline.
    let at = |t: f64| [0, 1].map(|axis| point[axis] + (middle[axis] - point[axis]) * t);
    if depth(point) >= edge {
        return point;
    }
    let (mut out, mut inner) = (0.0, 1.0);
    for _ in 0..40 {
        let half = (out + inner) * 0.5;
        if depth(at(half)) >= edge {
            inner = half;
        } else {
            out = half;
        }
    }
    at(inner)
}

/// Where each destination lies inside the area's outline.
fn place_positions(
    game: GameEdition,
    dests: &[Destination],
    shape: &Shape,
    maps: &GameMaps,
) -> Vec<[f64; 3]> {
    // The game's own position, for a destination in the space of the outline.
    let known = |destination: &Destination| {
        let [x, y, z] = destination.coordinates?;
        let id = warp::format_map_id(destination.map?);
        let (space, offset) = maps.space(game, &id)?;
        (shape.space.as_ref() == Some(&space) && [x, y, z].iter().all(|v| v.is_finite())).then(
            || {
                let on_map =
                    |v: f64, axis: usize| (v + offset[axis] - shape.raw_center[axis]) * shape.scale;
                ([on_map(x, 0), on_map(z, 1)], y * shape.scale)
            },
        )
    };
    let known: Vec<_> = dests.iter().map(known).collect();
    // The rest goes on a grid.
    let unplaced = known.iter().filter(|place| place.is_none()).count();
    let columns = (unplaced as f64).sqrt().ceil().max(1.0) as usize;
    let rows = unplaced.div_ceil(columns).max(1);
    let step = (shape.radius * 1.15 / columns.max(rows) as f64).clamp(11.0, 24.0);
    let mut cells = (0..).map(|cell| {
        let (column, row) = ((cell % columns) as f64, (cell / columns) as f64);
        [
            (column - (columns as f64 - 1.0) * 0.5) * step,
            ((rows as f64 - 1.0) * 0.5 - row) * step,
        ]
    });
    let (mut flat, heights): (Vec<_>, Vec<_>) = known
        .into_iter()
        .map(|place| place.unwrap_or_else(|| (cells.next().unwrap(), 0.0)))
        .map(|(point, height)| (inside(&shape.outline, point), height))
        .unzip();
    spread(&mut flat, &shape.outline);
    flat.into_iter()
        .zip(heights)
        .map(|([x, z], y)| [round2(x), round2(y), round2(z)])
        .collect()
}

/// Moves places that are too close to click apart, as far as the outline has
/// room.
fn spread(places: &mut [[f64; 2]], outline: &[[f64; 2]]) {
    const APART: f64 = 9.0;
    for _ in 0..200 {
        let mut moved = false;
        for i in 0..places.len() {
            for j in 0..i {
                let (dx, dz) = (places[i][0] - places[j][0], places[i][1] - places[j][1]);
                let distance = dx.hypot(dz);
                if distance >= APART - 0.1 {
                    continue;
                }
                let (ux, uz) = if distance < 0.01 {
                    let angle = i as f64 * 2.399_96;
                    (angle.cos(), angle.sin())
                } else {
                    (dx / distance, dz / distance)
                };
                let push = (APART - distance) * 0.5;
                places[i] = inside(
                    outline,
                    [places[i][0] + ux * push, places[i][1] + uz * push],
                );
                places[j] = inside(
                    outline,
                    [places[j][0] - ux * push, places[j][1] - uz * push],
                );
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
}

/// Pushes overlapping areas apart, keeping how they lie to each other.
fn separate_areas(areas: &mut [AreaData]) {
    let pad = 28.0;
    for _ in 0..160 {
        let mut moved = false;
        for i in 0..areas.len() {
            for j in (i + 1)..areas.len() {
                let dx = areas[j].center[0] - areas[i].center[0];
                let dz = areas[j].center[2] - areas[i].center[2];
                let min_dist = areas[i].radius + areas[j].radius + pad;
                let dist_sq = dx * dx + dz * dz;
                if dist_sq < min_dist * min_dist {
                    let dist = dist_sq.sqrt().max(0.1);
                    let push = (min_dist - dist) * 0.52;
                    let (ux, uz) = if dist_sq < 0.01 {
                        let a = (i * 7 + j) as f64 * 1.618;
                        (a.cos(), a.sin())
                    } else {
                        (dx / dist, dz / dist)
                    };
                    areas[i].center[0] -= ux * push;
                    areas[i].center[2] -= uz * push;
                    areas[j].center[0] += ux * push;
                    areas[j].center[2] += uz * push;
                    moved = true;
                }
            }
        }
        if !moved {
            break;
        }
    }
    for area in areas.iter_mut() {
        area.center[0] = round2(area.center[0]);
        area.center[2] = round2(area.center[2]);
    }
}

/// Joins the places of each area, and each area to the nearest one, with the
/// shortest lines that reach all of them (Prim's algorithm).
fn build_routes(areas: &[AreaData]) -> Vec<RouteOut> {
    let mut routes = Vec::new();
    let world_pos =
        |a: &AreaData, p: &PlaceOut| [a.center[0] + p.offset[0], a.center[2] + p.offset[2]];

    for area in areas {
        let m = area.places.len();
        if m < 2 {
            continue;
        }
        let mut in_tree = vec![false; m];
        in_tree[0] = true;
        for _ in 1..m {
            let mut best = None;
            for u in 0..m {
                if !in_tree[u] {
                    continue;
                }
                let pu = area.places[u].offset;
                for v in 0..m {
                    if in_tree[v] {
                        continue;
                    }
                    let pv = area.places[v].offset;
                    let d = (pu[0] - pv[0]).powi(2) + (pu[2] - pv[2]).powi(2);
                    if best.is_none_or(|(bd, _, _)| d < bd) {
                        best = Some((d, u, v));
                    }
                }
            }
            if let Some((_, u, v)) = best {
                in_tree[v] = true;
                routes.push(RouteOut {
                    from: area.places[u].id.clone(),
                    to: area.places[v].id.clone(),
                });
            }
        }
    }

    let n = areas.len();
    if n >= 2 {
        let mut in_tree = vec![false; n];
        in_tree[0] = true;
        for _ in 1..n {
            let mut best = None;
            for u in 0..n {
                if !in_tree[u] || areas[u].places.is_empty() {
                    continue;
                }
                for v in 0..n {
                    if in_tree[v] || areas[v].places.is_empty() {
                        continue;
                    }
                    let d = (areas[u].center[0] - areas[v].center[0]).powi(2)
                        + (areas[u].center[2] - areas[v].center[2]).powi(2);
                    if best.is_none_or(|(bd, _, _)| d < bd) {
                        best = Some((d, u, v));
                    }
                }
            }
            if let Some((_, u, v)) = best {
                in_tree[v] = true;
                // Pick the closest pair of places across areas `u` and `v`.
                let mut pair = (0, 0, f64::MAX);
                for (iu, pu) in areas[u].places.iter().enumerate() {
                    let wu = world_pos(&areas[u], pu);
                    for (iv, pv) in areas[v].places.iter().enumerate() {
                        let wv = world_pos(&areas[v], pv);
                        let d = (wu[0] - wv[0]).powi(2) + (wu[1] - wv[1]).powi(2);
                        if d < pair.2 {
                            pair = (iu, iv, d);
                        }
                    }
                }
                routes.push(RouteOut {
                    from: areas[u].places[pair.0].id.clone(),
                    to: areas[v].places[pair.1].id.clone(),
                });
            }
        }
    }
    routes
}

fn unique_id(used: &mut BTreeSet<String>, base: String) -> String {
    if used.insert(base.clone()) {
        return base;
    }
    for n in 2.. {
        let candidate = format!("{base}-{n}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    unreachable!()
}

/// The name on the map: Dark Souls Remastered's travel catalog shortens boss
/// names, and generic ones such as "Bonfire 1" need their area.
fn display_name(game: GameEdition, area_name: &str, dest: &Destination) -> String {
    if game == GameEdition::DarkSoulsRemastered && dest.kind == DestinationKind::Boss {
        return match dest.name.as_str() {
            "Quelagg" => "Chaos Witch Quelaag",
            "Pricilla" => "Crossbreed Priscilla",
            "Butterfly" => "Moonlight Butterfly",
            "Ceaseless" => "Ceaseless Discharge",
            "Firesage" => "Demon Firesage",
            "Centipede" => "Centipede Demon",
            "Nito" => "Gravelord Nito",
            "Gwyndolin" => "Dark Sun Gwyndolin",
            "Seath" => "Seath the Scaleless",
            "Gwyn" => "Gwyn, Lord of Cinder",
            "Artorias" => "Knight Artorias",
            "Kalameet" => "Black Dragon Kalameet",
            "Manus" => "Manus, Father of the Abyss",
            other => other,
        }
        .to_owned();
    }
    let raw = dest.name.trim();
    if dest.kind == DestinationKind::Checkpoint {
        if raw.eq_ignore_ascii_case("bonfire") {
            return area_name.to_owned();
        }
        let lower = raw.to_ascii_lowercase();
        if lower.starts_with("bonfire ")
            || matches!(
                lower.as_str(),
                "1st bonfire" | "entrance" | "start" | "interior" | "covenant" | "cell" | "bridge"
            )
        {
            return format!("{area_name} — {raw}");
        }
    }
    raw.to_owned()
}

/// The travel catalog's destinations by area, in the order it lists the areas.
fn group_by_area(
    game: GameEdition,
    title: Option<Title>,
    maps: &GameMaps,
) -> Result<Vec<(String, Vec<Destination>)>> {
    let mut destinations = warp::destinations_with_areas(game);
    for (destination, _) in &mut destinations {
        maps.locate(destination)?;
    }
    // Bosses, and all of Dark Souls II, are listed without an area. The other
    // destinations of their map name it.
    let mut by_map: HashMap<[u8; 4], String> = HashMap::new();
    let mut by_code: HashMap<String, String> = HashMap::new();
    for (destination, area) in &destinations {
        let area = area.trim();
        if area.is_empty() {
            continue;
        }
        if let Some(map) = destination.map {
            by_map.entry(map).or_insert_with(|| area.to_owned());
        }
        if let Some(code) = bloodborne_map(game, destination) {
            by_code.entry(code).or_insert_with(|| area.to_owned());
        }
    }
    let area_of = |destination: &Destination| {
        if game == GameEdition::Bloodborne {
            return match bloodborne_map(game, destination).as_deref() {
                Some("210") => "Hunter's Dream".to_owned(),
                code => code
                    .and_then(|code| by_code.get(code).cloned())
                    .unwrap_or_else(|| "Yharnam".to_owned()),
            };
        }
        let Some(map) = destination.map else {
            return "Overworld".to_owned();
        };
        let id = warp::format_map_id(map);
        by_map
            .get(&map)
            .cloned()
            .or_else(|| title.and_then(|t| t.map_name(&id).map(str::to_owned)))
            .unwrap_or(id)
    };

    let mut areas: Vec<(String, Vec<Destination>)> = Vec::new();
    for (destination, area) in destinations {
        let area = match area.trim() {
            "" => area_of(&destination),
            named => named.to_owned(),
        };
        match areas.iter_mut().find(|(name, _)| *name == area) {
            Some((_, destinations)) => destinations.push(destination),
            None => areas.push((area, vec![destination])),
        }
    }
    Ok(areas)
}

/// The three digits of a Bloodborne ID that stand for its map: `241` in
/// `checkpoint:2412950` and in `boss:12411700`.
fn bloodborne_map(game: GameEdition, destination: &Destination) -> Option<String> {
    if game != GameEdition::Bloodborne {
        return None;
    }
    let id = &destination.id;
    let digits = id
        .strip_prefix("boss:1")
        .or_else(|| id.strip_prefix("checkpoint:"))?;
    digits.get(..3).map(str::to_owned)
}

/// The map files of an area: those its destinations name, else those with the
/// area in their name.
fn maps_of(
    area: &str,
    destinations: &[Destination],
    footprints: &HashMap<String, MapFootprint>,
) -> Vec<String> {
    let named: BTreeSet<String> = destinations
        .iter()
        .filter_map(|d| d.map.map(warp::format_map_id))
        .filter(|id| footprints.contains_key(id))
        .collect();
    if !named.is_empty() {
        return named.into_iter().collect();
    }
    let area = slug(area);
    let similar: BTreeSet<String> = footprints
        .iter()
        .filter(|(_, map)| map.name.as_ref().is_some_and(|n| slug(n).contains(&area)))
        .map(|(id, _)| id.clone())
        .collect();
    similar.into_iter().collect()
}

fn build_areas(
    game: GameEdition,
    grouped: &[(String, Vec<Destination>)],
    maps: &GameMaps,
) -> Vec<AreaData> {
    // The app calls the space that holds all areas `world`.
    let mut area_ids = BTreeSet::from(["world".to_owned()]);
    let mut place_ids = BTreeSet::new();
    let mut areas = Vec::with_capacity(grouped.len());
    let mut apart = Vec::new();
    for (name, destinations) in grouped {
        let id = unique_id(&mut area_ids, slug(name));
        let area_maps = maps_of(name, destinations, &maps.footprints);
        let shape = build_shape(game, &area_maps, maps, destinations.len());
        if shape.space.is_none() && game != GameEdition::Bloodborne {
            eprintln!("  {name}: no map files, drawn as an octagon");
        }
        let places = destinations
            .iter()
            .zip(place_positions(game, destinations, &shape, maps))
            .map(|(destination, offset)| {
                let kind = match destination.kind {
                    DestinationKind::Boss => "boss",
                    DestinationKind::Checkpoint => "bonfire",
                };
                let name = display_name(game, name, destination);
                let place = match slug(&name) {
                    empty if empty.is_empty() => format!("{kind}-{id}"),
                    name => format!("{kind}-{name}"),
                };
                PlaceOut {
                    id: unique_id(&mut place_ids, place),
                    kind,
                    name,
                    destination: destination.id.clone(),
                    offset,
                }
            })
            .collect();
        if shape.world.is_none() {
            apart.push(areas.len());
        }
        areas.push(AreaData {
            id,
            name: name.clone(),
            center: shape
                .world
                .map_or([0.0; 3], |(world, center)| on_the_map(game, world, center)),
            outline: shape.outline,
            radius: shape.radius,
            places,
        });
    }
    arrange_below(&mut areas, &apart);
    separate_areas(&mut areas);
    areas
}

/// Where a point of the game's world goes on the map. Areas are drawn larger
/// than they are, so the world only has room for them to stay in order.
fn on_the_map(game: GameEdition, world: u8, [x, z]: [f64; 2]) -> [f64; 3] {
    let [x, z] = match (game, world) {
        // The Lands Between around the origin, the Realm of Shadow next to them.
        (GameEdition::EldenRing, 61) => [
            (x - 42.0 * TILE) * 0.3 + 900.0,
            (z - 44.0 * TILE) * 0.3 + 200.0,
        ],
        (GameEdition::EldenRing, _) => [(x - 42.0 * TILE) * 0.3, (z - 44.0 * TILE) * 0.3],
        _ => [x * 0.85, z * 0.85],
    };
    [x, 0.0, z]
}

/// Puts the areas that aren't in a shared world in rows below the ones that are.
fn arrange_below(areas: &mut [AreaData], apart: &[usize]) {
    let placed: Vec<_> = (0..areas.len())
        .filter(|index| !apart.contains(index))
        .map(|index| (areas[index].center, areas[index].radius))
        .collect();
    let middle = match placed.len() {
        0 => 0.0,
        count => placed.iter().map(|(center, _)| center[0]).sum::<f64>() / count as f64,
    };
    let top = placed
        .iter()
        .map(|(center, radius)| center[2] - radius - 130.0)
        .fold(0.0, f64::min);
    // Wider than high, like the window.
    let columns = (apart.len() as f64 * 1.6).sqrt().ceil().max(1.0) as usize;
    for (cell, &index) in apart.iter().enumerate() {
        let (column, row) = ((cell % columns) as f64, (cell / columns) as f64);
        areas[index].center = [
            middle + (column - (columns as f64 - 1.0) * 0.5) * 210.0,
            0.0,
            top - row * 190.0,
        ];
    }
}

fn write_tables(folder: &Path, areas: &[AreaData], routes: &[RouteOut]) -> Result<()> {
    let mut layers = String::from("area\tcenter\tname\n");
    let mut geometry = String::from("layer\tkind\tpoints\n");
    let mut places = String::from("id\tkind\tname\tarea\tdestination\toffset\n");
    for area in areas {
        writeln!(
            layers,
            "{}\t{}\t{}",
            area.id,
            fmt_pt(area.center),
            area.name
        )?;
        writeln!(geometry, "{}\toutline\t{}", area.id, fmt_pts(&area.outline))?;
        for place in &area.places {
            let (id, kind, name) = (&place.id, place.kind, &place.name);
            let offset = fmt_pt(place.offset);
            writeln!(
                places,
                "{id}\t{kind}\t{name}\t{}\t{}\t{offset}",
                area.id, place.destination
            )?;
        }
    }
    let mut lines = String::from("from\tto\n");
    for route in routes {
        writeln!(lines, "{}\t{}", route.from, route.to)?;
    }
    fs::create_dir_all(folder)?;
    for (name, table) in [
        ("layers", layers),
        ("geometry", geometry),
        ("places", places),
        ("routes", lines),
    ] {
        fs::write(folder.join(name).with_extension("tsv"), table)?;
    }
    Ok(())
}

fn build_game(game: GameEdition, out_root: &Path) -> Result<()> {
    let name = game_dir_name(game);
    eprintln!("{name}");
    let title = game_title(game);
    let maps = match title {
        Some(title) => GameMaps::read(title)?,
        None => GameMaps::default(),
    };
    let areas = build_areas(game, &group_by_area(game, title, &maps)?, &maps);
    let routes = build_routes(&areas);
    write_tables(&out_root.join(name), &areas, &routes)?;
    eprintln!(
        "  {} areas, {} places, {} routes",
        areas.len(),
        areas.iter().map(|a| a.places.len()).sum::<usize>(),
        routes.len()
    );
    Ok(())
}

fn main() -> Result<()> {
    let out_root = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("data/maps/tables"));
    for game in GameEdition::ALL {
        build_game(game, &out_root).with_context(|| format!("building {game:?}"))?;
    }
    Ok(())
}
