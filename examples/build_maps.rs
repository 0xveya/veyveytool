//! Writes the 2D maps in `data/maps/tables/<game>/` from the installed games'
//! map files and the travel catalogs. `data/maps/README.md` says how.
use anyhow::{Context, Result};
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use veyveytool_core::maps::GameEdition;
use veyveytool_core::maps::warp::{self, Destination, DestinationKind};
use veyveytool_inspector::map3d::MapFootprint;
use veyveytool_inspector::{Catalog, Title, discover};

const OBSERVED_ON: &str = "2026-12-23";

struct AreaData {
    id: String,
    name: String,
    center: [f64; 3],
    outline: Vec<[f64; 3]>,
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
    id: String,
    kind: &'static str,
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

fn fmt_pts(pts: &[[f64; 3]]) -> String {
    let mut out = String::from("[");
    for (i, &p) in pts.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&fmt_pt(p));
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
fn octagon(rx: f64, rz: f64) -> Vec<[f64; 3]> {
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
    .into_iter()
    .map(|[x, z]| [round2(x), 0.0, round2(z)])
    .collect()
}

/// The outline of every map of an installed game, by map ID.
fn load_footprints(title: Title) -> HashMap<String, MapFootprint> {
    let mut out = HashMap::new();
    let Some(install) = discover()
        .installations
        .into_iter()
        .find(|i| i.edition == title)
    else {
        eprintln!("  (no local install found for {})", title.label());
        return out;
    };
    let Ok(catalog) = Catalog::open(&install.root) else {
        eprintln!("  (failed to open {})", install.root.display());
        return out;
    };
    let maps = catalog.maps();
    for info in maps.iter() {
        // Skip test/template MSBs (m99_*).
        if info.id.starts_with("m99_") {
            continue;
        }
        if let Ok(fp) = catalog.map_footprint(&info.id)
            && !fp.points.is_empty()
        {
            out.insert(info.id.clone(), fp);
        }
    }
    eprintln!("  read {} maps from {}", out.len(), install.root.display());
    out
}

struct FootprintTransform {
    raw_center: [f64; 2],
    scale: f64,
    outline: Vec<[f64; 3]>,
    radius: f64,
    world_seed: Option<[f64; 2]>,
}

fn build_footprint(
    game: GameEdition,
    map_ids: &[String],
    footprints: &HashMap<String, MapFootprint>,
    place_count: usize,
) -> FootprintTransform {
    let mut pts: Vec<[f32; 2]> = Vec::new();
    let mut seed_sum = [0.0f64; 2];
    let mut seed_n = 0usize;
    for id in map_ids {
        if let Some(fp) = footprints.get(id) {
            pts.extend_from_slice(&fp.points);
            if let Some(s) = map_world_seed(game, id, &fp.points) {
                seed_sum[0] += s[0];
                seed_sum[1] += s[1];
                seed_n += 1;
            }
        }
    }
    let world_seed =
        (seed_n > 0).then(|| [seed_sum[0] / seed_n as f64, seed_sum[1] / seed_n as f64]);
    let target_r = (36.0 + (place_count as f64).sqrt() * 14.0).clamp(42.0, 92.0);
    let trimmed = trim_outliers(&pts);
    let hull = convex_hull(trimmed);
    if hull.len() < 3 {
        return FootprintTransform {
            raw_center: [0.0, 0.0],
            scale: 1.0,
            outline: octagon(target_r, target_r * 0.78),
            radius: target_r,
            world_seed,
        };
    }
    let (mut min_x, mut max_x) = (f64::MAX, f64::MIN);
    let (mut min_z, mut max_z) = (f64::MAX, f64::MIN);
    for &[x, z] in &hull {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_z = min_z.min(z);
        max_z = max_z.max(z);
    }
    let cx = (min_x + max_x) * 0.5;
    let cz = (min_z + max_z) * 0.5;
    let span = (max_x - min_x).max(max_z - min_z).max(1.0);
    let scale = (target_r * 2.0) / span;
    let outline: Vec<[f64; 3]> = hull
        .into_iter()
        .map(|[x, z]| [round2((x - cx) * scale), 0.0, round2((z - cz) * scale)])
        .collect();
    let max_r = outline
        .iter()
        .map(|p| (p[0] * p[0] + p[2] * p[2]).sqrt())
        .fold(target_r, f64::max);
    FootprintTransform {
        raw_center: [cx, cz],
        scale,
        outline,
        radius: max_r,
        world_seed,
    }
}

/// Where a map lies in the world, for games whose maps share coordinates.
fn map_world_seed(game: GameEdition, map_id: &str, pts: &[[f32; 2]]) -> Option<[f64; 2]> {
    match game {
        GameEdition::DarkSoulsRemastered => {
            // Lordran maps share one world space; Asylum (m18_01) and Painted
            // World (m11_00) sit in separate spaces.
            if map_id.starts_with("m18_01") || map_id.starts_with("m11_00") || pts.is_empty() {
                return None;
            }
            let trimmed = trim_outliers(pts);
            let n = trimmed.len() as f64;
            let sx: f64 = trimmed.iter().map(|p| p[0]).sum();
            let sz: f64 = trimmed.iter().map(|p| p[1]).sum();
            Some([sx / n * 0.85, sz / n * 0.85])
        }
        GameEdition::EldenRing => {
            // Overworld tiles m60_XX_YY_00 and Shadow Realm m61_XX_YY_00 sit on a 256m grid.
            let parts: Vec<&str> = map_id.strip_prefix('m')?.split('_').collect();
            if parts.len() < 3 {
                return None;
            }
            let area: u32 = parts[0].parse().ok()?;
            let gx: f64 = parts[1].parse().ok()?;
            let gy: f64 = parts[2].parse().ok()?;
            match area {
                60 => Some([(gx - 42.0) * 140.0, (gy - 44.0) * 140.0]),
                61 => Some([(gx - 42.0) * 140.0 + 1100.0, (gy - 44.0) * 140.0 + 900.0]),
                _ => None,
            }
        }
        _ => None,
    }
}

fn place_positions(
    dests: &[Destination],
    fp: &FootprintTransform,
    has_real_msb: bool,
) -> Vec<[f64; 3]> {
    let n = dests.len();
    let mut positions: Vec<[f64; 3]> = Vec::with_capacity(n);
    let mut unplaced = Vec::new();
    let max_d = fp.radius * 0.72;
    for (idx, d) in dests.iter().enumerate() {
        if has_real_msb
            && let Some([x, y, z]) = d.coordinates
            && x.is_finite()
            && z.is_finite()
        {
            let mut lx = (x - fp.raw_center[0]) * fp.scale;
            let mut lz = (z - fp.raw_center[1]) * fp.scale;
            let dist = (lx * lx + lz * lz).sqrt();
            if dist > max_d && dist > 1e-3 {
                lx = lx / dist * max_d;
                lz = lz / dist * max_d;
            }
            positions.push([round2(lx), round2(y * fp.scale), round2(lz)]);
        } else {
            positions.push([0.0, 0.0, 0.0]);
            unplaced.push(idx);
        }
    }
    // Lay out places without native coordinates neatly on a grid inside the outline.
    let cols = (unplaced.len() as f64).sqrt().ceil().max(1.0) as usize;
    let rows = unplaced.len().div_ceil(cols).max(1);
    let step = (fp.radius * 1.15 / cols.max(rows) as f64).clamp(11.0, 24.0);
    for (k, idx) in unplaced.into_iter().enumerate() {
        let c = k % cols;
        let r = k / cols;
        let x = (c as f64 - (cols as f64 - 1.0) * 0.5) * step;
        let z = ((rows as f64 - 1.0) * 0.5 - r as f64) * step;
        positions[idx] = [round2(x), 0.0, round2(z)];
    }
    // Nudge coinciding pins apart slightly so every pin is individually clickable.
    for i in 0..positions.len() {
        for j in 0..i {
            let dx = positions[i][0] - positions[j][0];
            let dz = positions[i][2] - positions[j][2];
            if dx * dx + dz * dz < 64.0 {
                let angle = (i as f64) * 2.39996;
                positions[i][0] = round2(positions[i][0] + angle.cos() * 9.0);
                positions[i][2] = round2(positions[i][2] + angle.sin() * 9.0);
            }
        }
    }
    positions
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
        for step in 1..m {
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
                    id: format!("path-{}-{step}", area.id),
                    kind: "path",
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
        for step in 1..n {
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
                    id: format!("conn-{}-{}-{step}", areas[u].id, areas[v].id),
                    kind: "connection",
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
fn group_by_area(game: GameEdition, title: Option<Title>) -> Vec<(String, Vec<Destination>)> {
    let destinations = warp::destinations_with_areas(game);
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
            .or_else(|| title.and_then(|t| t.map_name(&id)))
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
    areas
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
    footprints: &HashMap<String, MapFootprint>,
) -> Vec<AreaData> {
    // The app calls the space that holds all areas `world`.
    let mut area_ids = BTreeSet::from(["world".to_owned()]);
    let mut place_ids = BTreeSet::new();
    let columns = (grouped.len() as f64).sqrt().ceil().max(1.0) as usize;
    let mut areas = Vec::with_capacity(grouped.len());
    for (index, (name, destinations)) in grouped.iter().enumerate() {
        let id = unique_id(&mut area_ids, slug(name));
        let maps = maps_of(name, destinations, footprints);
        let footprint = build_footprint(game, &maps, footprints, destinations.len());
        let offsets = place_positions(destinations, &footprint, !maps.is_empty());
        let places = destinations
            .iter()
            .zip(offsets)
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
        let on_grid = [
            ((index % columns) as f64 - (columns as f64 - 1.0) * 0.5) * 210.0,
            0.0,
            -((index / columns) as f64) * 190.0,
        ];
        areas.push(AreaData {
            id,
            name: name.clone(),
            center: footprint.world_seed.map_or(on_grid, |[x, z]| [x, 0.0, z]),
            outline: footprint.outline,
            radius: footprint.radius,
            places,
        });
    }
    separate_areas(&mut areas);
    areas
}

fn write_tables(folder: &Path, game: &str, areas: &[AreaData], routes: &[RouteOut]) -> Result<()> {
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
    let mut lines = String::from("id\tkind\tfrom\tto\n");
    for route in routes {
        writeln!(
            lines,
            "{}\t{}\t{}\t{}",
            route.id, route.kind, route.from, route.to
        )?;
    }
    let source = format!("uri\tobserved_on\nveyveytool://native-maps/{game}\t{OBSERVED_ON}\n");
    fs::create_dir_all(folder)?;
    for (name, table) in [
        ("source", source),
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
    let footprints = title.map(load_footprints).unwrap_or_default();
    let areas = build_areas(game, &group_by_area(game, title), &footprints);
    let routes = build_routes(&areas);
    write_tables(&out_root.join(name), name, &areas, &routes)?;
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
