//! Clean-room generator for `data/maps/tables/<game>/*.tsv`.
//!
//! Reads real MSB level geometry and placements from locally installed copies
//! of Dark Souls Remastered, Dark Souls II SotFS, Dark Souls III and Elden
//! Ring (through `veyveytool-inspector`), combines them with our GPL-3.0
//! travel catalogs (`veyveytool-core::maps::warp`) for all five games
//! (including Bloodborne), and writes the TSVs that `veyveytool-map-macros`
//! compiles into the binary.
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet, HashMap};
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
    area: String,
    destination: Option<String>,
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

/// Clean rounded octagon outline of radius `(rx, rz)`.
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

/// Load all MSB footprints from an installed game directory.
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
    eprintln!(
        "  loaded {} real MSBs from {}",
        out.len(),
        install.root.display()
    );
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

/// Geographic seed for games whose MSBs share a real world coordinate space.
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

/// Separate overlapping area circles deterministically while keeping relative layout.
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

/// Build intra-area MST routes and inter-area progression links.
fn build_routes(areas: &[AreaData]) -> Vec<RouteOut> {
    let mut routes = Vec::new();
    let world_pos =
        |a: &AreaData, p: &PlaceOut| [a.center[0] + p.offset[0], a.center[2] + p.offset[2]];

    // Intra-area Prim MST over places.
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

    // Inter-area Prim MST connecting every area to its closest geographic neighbor.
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

/// Normalize DSR boss names like "Quelagg" -> "Chaos Witch Quelaag" where the
/// travel table uses short labels, keeping canonical names for map searches.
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
    // Qualify generic checkpoint labels ("Bonfire", "Bonfire 1", "Entrance", "Start")
    // with their area name so pins and search results are unambiguous.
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

fn build_game(game: GameEdition, out_root: &Path) -> Result<()> {
    let dir_name = game_dir_name(game);
    eprintln!("Building clean-room map tables for {dir_name} ({game:?})...");
    let title = game_title(game);
    let footprints = title.map(load_footprints).unwrap_or_default();

    // First pass: map native map IDs (`mAA_BB_CC_DD`) and Bloodborne's 3-digit
    // map codes (`checkpoint:2412950` -> `241`) to known area names from named
    // travel entries so bosses join the same areas as their checkpoints.
    let all_dests = warp::destinations_with_areas(game);
    let mut map_to_area: HashMap<[u8; 4], String> = HashMap::new();
    let mut bb_code_to_area: HashMap<String, String> = HashMap::new();
    for (dest, area_name) in &all_dests {
        let trimmed = area_name.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(m) = dest.map {
            map_to_area.entry(m).or_insert_with(|| trimmed.to_owned());
        }
        if game == GameEdition::Bloodborne
            && let Some(num) = dest.id.strip_prefix("checkpoint:")
            && num.len() >= 3
        {
            bb_code_to_area
                .entry(num[..3].to_owned())
                .or_insert_with(|| trimmed.to_owned());
        }
    }

    // Group travel catalog destinations by area, resolving unnamed bosses/DS2
    // bonfires to their native map's real area name.
    let mut area_order: Vec<String> = Vec::new();
    let mut by_area: BTreeMap<String, Vec<Destination>> = BTreeMap::new();
    for (dest, area_name) in all_dests {
        let label = if !area_name.trim().is_empty() {
            area_name.trim().to_owned()
        } else if game == GameEdition::Bloodborne {
            let code = dest
                .id
                .strip_prefix("boss:1")
                .or_else(|| dest.id.strip_prefix("checkpoint:"))
                .and_then(|s| s.get(..3));
            match code {
                Some("210") => "Hunter's Dream".to_owned(),
                Some(c) => bb_code_to_area
                    .get(c)
                    .cloned()
                    .unwrap_or_else(|| "Yharnam".to_owned()),
                None => "Yharnam".to_owned(),
            }
        } else if let Some(m) = dest.map {
            let id = warp::format_map_id(m);
            map_to_area
                .get(&m)
                .cloned()
                .or_else(|| title.and_then(|t| t.map_name(&id)))
                .unwrap_or(id)
        } else {
            "Overworld".to_owned()
        };
        if !by_area.contains_key(&label) {
            area_order.push(label.clone());
        }
        by_area.entry(label).or_default().push(dest);
    }

    // Reserve `"world"` because `tables.rs` uses it for the root space.
    let mut used_area_ids = BTreeSet::from(["world".to_owned()]);
    let mut used_place_ids = BTreeSet::new();
    let mut areas: Vec<AreaData> = Vec::new();
    let cols = (area_order.len() as f64).sqrt().ceil().max(1.0) as usize;

    for (idx, area_name) in area_order.iter().enumerate() {
        let dests = &by_area[area_name];
        let area_id = unique_id(&mut used_area_ids, slug(area_name));

        // Match MSBs by explicit native map ID first, then by Smithbox map name.
        let mut map_ids: BTreeSet<String> = BTreeSet::new();
        for d in dests {
            if let Some(m) = d.map {
                let id = warp::format_map_id(m);
                if footprints.contains_key(&id) {
                    map_ids.insert(id);
                }
            }
        }
        if map_ids.is_empty() {
            let needle = slug(area_name);
            for (id, fp) in &footprints {
                if let Some(name) = &fp.name
                    && slug(name).contains(&needle)
                {
                    map_ids.insert(id.clone());
                }
            }
        }
        let map_id_list: Vec<String> = map_ids.into_iter().collect();
        let has_real_msb = !map_id_list.is_empty();
        let fp = build_footprint(game, &map_id_list, &footprints, dests.len());

        let offsets = place_positions(dests, &fp, has_real_msb);
        let mut places = Vec::with_capacity(dests.len());
        for (d, offset) in dests.iter().zip(offsets) {
            let kind = match d.kind {
                DestinationKind::Boss => "boss",
                DestinationKind::Checkpoint => "bonfire",
            };
            let name = display_name(game, area_name, d);
            let raw_slug = slug(&name);
            let pid = unique_id(
                &mut used_place_ids,
                if raw_slug.is_empty() {
                    format!("{kind}-{area_id}")
                } else {
                    format!("{kind}-{raw_slug}")
                },
            );
            places.push(PlaceOut {
                id: pid,
                kind,
                name,
                area: area_id.clone(),
                destination: Some(d.id.clone()),
                offset,
            });
        }

        let default_center = [
            ((idx % cols) as f64 - (cols as f64 - 1.0) * 0.5) * 210.0,
            0.0,
            -((idx / cols) as f64) * 190.0,
        ];
        let center = fp.world_seed.map_or(default_center, |[x, z]| [x, 0.0, z]);
        areas.push(AreaData {
            id: area_id,
            name: area_name.clone(),
            center,
            outline: fp.outline,
            radius: fp.radius,
            places,
        });
    }

    separate_areas(&mut areas);
    let routes = build_routes(&areas);

    let mut layers_tsv = String::from("area\tfloor\tcenter\tname\n");
    let mut geometry_tsv = String::from("layer\tkind\tpoints\n");
    let mut places_tsv = String::from("id\tkind\tname\tarea\tfloor\tdestination\toffset\n");
    let mut routes_tsv =
        String::from("id\tkind\tfrom\tfrom_xyz\tto\tto_xyz\tone_way\tvia\trequirements\n");

    for area in &areas {
        let _ = writeln!(
            layers_tsv,
            "{}\t\t{}\t{}",
            area.id,
            fmt_pt(area.center),
            area.name
        );
        let _ = writeln!(
            geometry_tsv,
            "{}\toutline\t{}",
            area.id,
            fmt_pts(&area.outline)
        );
        for p in &area.places {
            let _ = writeln!(
                places_tsv,
                "{}\t{}\t{}\t{}\t\t{}\t{}",
                p.id,
                p.kind,
                p.name,
                p.area,
                p.destination.as_deref().unwrap_or(""),
                fmt_pt(p.offset)
            );
        }
    }
    for r in &routes {
        let _ = writeln!(
            routes_tsv,
            "{}\t{}\t{}\t\t{}\t\tfalse\t[]\t[]",
            r.id, r.kind, r.from, r.to
        );
    }

    // Deterministic FNV-1a/SHA-style digest via sha256sum or simple hex hash for source.tsv.
    let mut hasher = SimpleSha256::new();
    hasher.update(layers_tsv.as_bytes());
    hasher.update(geometry_tsv.as_bytes());
    hasher.update(places_tsv.as_bytes());
    hasher.update(routes_tsv.as_bytes());
    let digest = hasher.hex();
    let source_tsv = format!(
        "uri\tobserved_on\tsha256\nveyveytool://native-maps/{dir_name}\t{OBSERVED_ON}\t{digest}\n"
    );

    let dir = out_root.join(dir_name);
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("source.tsv"), source_tsv)?;
    fs::write(dir.join("layers.tsv"), layers_tsv)?;
    fs::write(dir.join("geometry.tsv"), geometry_tsv)?;
    fs::write(dir.join("places.tsv"), places_tsv)?;
    fs::write(dir.join("routes.tsv"), routes_tsv)?;
    eprintln!(
        "  wrote {dir_name}: {} areas, {} places, {} routes",
        areas.len(),
        areas.iter().map(|a| a.places.len()).sum::<usize>(),
        routes.len()
    );
    Ok(())
}

/// Minimal FIPS 180-4 SHA-256 so the generator needs no extra dependency.
struct SimpleSha256 {
    buf: Vec<u8>,
}

impl SimpleSha256 {
    fn new() -> Self {
        Self { buf: Vec::new() }
    }
    fn update(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }
    fn hex(mut self) -> String {
        const K: [u32; 64] = [
            0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
            0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
            0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
            0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
            0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
            0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
            0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
            0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
            0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
            0xc67178f2,
        ];
        let mut h: [u32; 8] = [
            0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
            0x5be0cd19,
        ];
        let bit_len = (self.buf.len() as u64) * 8;
        self.buf.push(0x80);
        while self.buf.len() % 64 != 56 {
            self.buf.push(0);
        }
        self.buf.extend_from_slice(&bit_len.to_be_bytes());
        for chunk in self.buf.as_chunks::<64>().0 {
            let mut w = [0u32; 64];
            for i in 0..16 {
                w[i] = u32::from_be_bytes([
                    chunk[i * 4],
                    chunk[i * 4 + 1],
                    chunk[i * 4 + 2],
                    chunk[i * 4 + 3],
                ]);
            }
            for i in 16..64 {
                let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
                let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
                w[i] = w[i - 16]
                    .wrapping_add(s0)
                    .wrapping_add(w[i - 7])
                    .wrapping_add(s1);
            }
            let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
            for i in 0..64 {
                let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                let ch = (e & f) ^ ((!e) & g);
                let t1 = hh
                    .wrapping_add(s1)
                    .wrapping_add(ch)
                    .wrapping_add(K[i])
                    .wrapping_add(w[i]);
                let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                let maj = (a & b) ^ (a & c) ^ (b & c);
                let t2 = s0.wrapping_add(maj);
                hh = g;
                g = f;
                f = e;
                e = d.wrapping_add(t1);
                d = c;
                c = b;
                b = a;
                a = t1.wrapping_add(t2);
            }
            for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
                *slot = slot.wrapping_add(delta);
            }
        }
        let mut out = String::with_capacity(64);
        for word in h {
            let _ = write!(out, "{word:08x}");
        }
        out
    }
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
