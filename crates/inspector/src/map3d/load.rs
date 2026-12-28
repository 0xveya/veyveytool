//! Loading a map: its MSB, the models it names, their textures, and the parts
//! placed in the world.
use super::assets::{
    ds2_map_pieces, load_map_textures, resolve_model_path, texture_stem, unit_box_mesh, with_flver,
};
use super::msb::{MsbPart, ParsedMsb, parse_msb};
use super::{
    MapDetail, MapEnemy, MapFootprint, MapInfo, MapInstance, MapLayers, MapLoadStats, MapMesh,
    MapScene, msb_transform, transform_aabb,
};
use crate::{Catalog, Enemy, Source, Title};
use anyhow::{Context, Result};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;
use veyveytool_arena::scratch_streaming;
use veyveytool_formats::dcx;
use veyveytool_viewport::glam::Vec3;
use veyveytool_viewport::{Flver, Mesh};

/// Objects larger than this are skyboxes, clouds, fog cards or exotic
/// compressed assets.
const MAX_OBJECT_SIZE: f32 = 160.0;

impl Catalog {
    /// Every MSB map available in this game installation, sorted by map id.
    pub fn maps(&self) -> Arc<[MapInfo]> {
        self.maps.get_or_init(|| self.list_maps().into()).clone()
    }

    fn list_maps(&self) -> Vec<MapInfo> {
        let mut by_id = std::collections::BTreeMap::new();
        for path in self
            .source()
            .list("/map/")
            .into_iter()
            .chain(self.source().list("/mapstudio/"))
        {
            if !(path.ends_with(".msb") || path.ends_with(".msb.dcx")) {
                continue;
            }
            let file = path.rsplit('/').next().unwrap_or(&path);
            let id = file
                .strip_suffix(".msb.dcx")
                .or_else(|| file.strip_suffix(".msb"))
                .unwrap_or(file)
                .to_ascii_lowercase();
            // Skip tiny/template MSBs unless nothing else matches.
            if id.starts_with('m') {
                let name = self.title.map_name(&id).map(str::to_owned);
                by_id
                    .entry(id.clone())
                    .or_insert(MapInfo { id, name, path });
            }
        }
        by_id.into_values().collect()
    }

    /// Read only the MSB placements and regions of `map_id` (no FLVERs or textures).
    pub fn map_footprint(&self, map_id: &str) -> Result<MapFootprint> {
        let target_id = map_id.to_ascii_lowercase();
        let map_info = self
            .maps()
            .iter()
            .find(|m| m.id == target_id)
            .cloned()
            .with_context(|| format!("map {map_id} not found in {}", self.title.label()))?;
        let parsed = self.read_map_msb(&map_info)?;
        let enemy_names = EnemyNames::new(self.title, &self.enemies);
        let mut points = Vec::with_capacity(parsed.parts.len());
        let mut enemies = Vec::new();
        for part in &parsed.parts {
            let p = part.position;
            if p.x.is_finite() && p.y.is_finite() && p.z.is_finite() {
                points.push([p.x, p.z]);
            }
            if part.layer == MapLayers::ENEMIES {
                let (display, is_boss) = enemy_names.get(&part.model_name);
                if !display.is_empty() && p.x.is_finite() && p.y.is_finite() && p.z.is_finite() {
                    enemies.push((display, is_boss, [p.x, p.y, p.z]));
                }
            }
        }
        let regions = parsed
            .regions
            .into_iter()
            .filter(|r| {
                r.position.x.is_finite() && r.position.y.is_finite() && r.position.z.is_finite()
            })
            .map(|r| (r.name, [r.position.x, r.position.y, r.position.z]))
            .collect();
        Ok(MapFootprint {
            id: map_info.id,
            name: map_info.name,
            points,
            enemies,
            regions,
        })
    }

    /// Unpack and build a 3D [`MapScene`] for `map_id` (e.g. `"m10_01_00_00"`).
    ///
    /// Uses `(archive, offset)`-sorted parallel batch I/O and either
    /// `Flver::parse_geometry_only` ([`MapDetail::Simplified`]) or full FLVER +
    /// mip-capped DDS textures ([`MapDetail::FullRes`]).
    pub fn load_map_scene(
        &self,
        map_id: &str,
        detail: MapDetail,
        load_layers: MapLayers,
    ) -> Result<MapScene> {
        let total_t0 = Instant::now();
        let target_id = map_id.to_ascii_lowercase();
        let map_info = self
            .maps()
            .iter()
            .find(|m| m.id == target_id)
            .cloned()
            .with_context(|| format!("map {map_id} not found in {}", self.title.label()))?;
        let mut stats = MapLoadStats::default();

        let msb_t0 = Instant::now();
        let parsed = self.read_map_msb(&map_info)?;
        stats.msb_ms = ms_since(msb_t0);

        let mut models = ModelList::default();
        models.add_files(&parsed.parts, load_layers, |layer, model| {
            resolve_model_path(self.source(), self.title, &map_info.id, layer, model)
        });
        let pieces =
            if self.title == Title::DarkSouls2Scholar && load_layers.has(MapLayers::MAP_PIECES) {
                ds2_map_pieces(self.source(), &map_info.id, &piece_files(&parsed.parts))
            } else {
                FxHashMap::default()
            };
        models.add_pieces(&parsed.parts, &pieces);

        let io_t0 = Instant::now();
        let raw_files = models.read(self.source(), pieces);
        stats.io_ms = ms_since(io_t0);

        let parse_t0 = Instant::now();
        let matbins = match detail {
            MapDetail::FullRes { .. } if self.title == Title::EldenRing => Some(self.matbins()),
            _ => None,
        };
        let loaded: Vec<Vec<LoadedMesh>> = raw_files
            .into_par_iter()
            .zip(models.list.par_iter())
            .map(|(raw, model)| {
                raw.ok()
                    .and_then(|raw| load_meshes(&raw, model.layer, detail, matbins))
                    .unwrap_or_default()
            })
            .collect();
        stats.parse_ms = ms_since(parse_t0);

        let tex_t0 = Instant::now();
        let (mut meshes, albedos, ranges) = flatten(loaded);
        if let MapDetail::FullRes { max_texture } = detail {
            let needed: FxHashSet<String> = albedos.iter().flatten().cloned().collect();
            let textures = load_map_textures(
                self.source(),
                self.title,
                &map_info.id,
                &needed,
                max_texture,
            );
            for (mesh, albedo) in meshes.iter_mut().zip(albedos) {
                mesh.texture = albedo.and_then(|stem| textures.get(&stem).cloned());
            }
        }
        stats.texture_ms = ms_since(tex_t0);

        let enemy_names = EnemyNames::new(self.title, &self.enemies);
        let placed = Placed::new(parsed.parts, &mut meshes, &enemy_names, |part| {
            models.index_of(part).map(|i| ranges[i].clone())
        });

        stats.unique_models = models.list.len();
        stats.instances = placed.instances.len();
        stats.triangles = placed.triangles;
        stats.enemies = placed.enemies.len();
        stats.regions = parsed.regions.len();
        stats.total_ms = ms_since(total_t0);
        let mut scene = MapScene {
            map_id: map_info.id,
            detail,
            meshes,
            bounds: placed.bounds(),
            instances: placed.instances,
            enemies: placed.enemies,
            regions: parsed.regions,
            stats,
        };
        scene.drop_backdrops();
        Ok(scene)
    }

    /// Parses `map_info`'s MSB and, for Elden Ring small overworld tiles
    /// (`m60_*_V0` / `m61_*_V0`), merges the child-prefixed assets and enemies
    /// stored in its covering medium (`_V1`) and large (`_V2`) tiles.
    fn read_map_msb(&self, map_info: &MapInfo) -> Result<ParsedMsb> {
        let msb_raw = self.source().read(&map_info.path)?;
        let mut parsed = scratch_streaming(|arena| {
            let dec = dcx::decompress_in(&msb_raw, arena)?;
            parse_msb(&dec, self.title)
        })?;
        if self.title != Title::EldenRing {
            return Ok(parsed);
        }
        let parents = covering_overworld_tiles(&map_info.id);
        if parents.is_empty() {
            return Ok(parsed);
        }
        let maps = self.maps();
        let prefix = format!("{}-", map_info.id);
        for (parent_id, delta) in parents {
            let Some(parent_info) = maps.iter().find(|m| m.id == parent_id) else {
                continue;
            };
            let Ok(parent_raw) = self.source().read(&parent_info.path) else {
                continue;
            };
            let Ok(parent_msb) = scratch_streaming(|arena| {
                let dec = dcx::decompress_in(&parent_raw, arena)?;
                parse_msb(&dec, self.title)
            }) else {
                continue;
            };
            // Keep only assets and enemies that belong to this child tile.
            // Parent MapPieces are lower-detail terrain LODs duplicating the
            // child tile's own terrain.
            for mut part in parent_msb.parts {
                if !matches!(part.layer, MapLayers::OBJECTS | MapLayers::ENEMIES) {
                    continue;
                }
                if part
                    .name
                    .get(..prefix.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(&prefix))
                {
                    part.position += delta;
                    parsed.parts.push(part);
                }
            }
        }
        Ok(parsed)
    }
}

/// For an Elden Ring small overworld tile (`m60_XX_YY_V0` or `m61_XX_YY_V0`),
/// returns the covering medium (`_V1`, 512 m) and large (`_V2`, 1024 m) tile
/// IDs together with the translation offset that moves a part from that parent
/// tile's local origin into the child tile's coordinate frame.
fn covering_overworld_tiles(map_id: &str) -> Vec<(String, Vec3)> {
    let Some((area, x, z, version)) = parse_overworld_tile(map_id) else {
        return Vec::new();
    };
    if version % 10 != 0 {
        return Vec::new();
    }
    let child_origin = tile_world_origin(x, z, 0);
    [1u8, 2u8]
        .into_iter()
        .map(|level| {
            let px = x >> level;
            let pz = z >> level;
            let parent_id = format!("m{area:02}_{px:02}_{pz:02}_{:02}", version + level);
            let delta = tile_world_origin(px, pz, level) - child_origin;
            (parent_id, delta)
        })
        .collect()
}

fn parse_overworld_tile(map_id: &str) -> Option<(u8, u8, u8, u8)> {
    let rest = map_id
        .strip_prefix('m')
        .or_else(|| map_id.strip_prefix('M'))?;
    let mut parts = rest.split('_');
    let area: u8 = parts.next()?.parse().ok()?;
    let x: u8 = parts.next()?.parse().ok()?;
    let z: u8 = parts.next()?.parse().ok()?;
    let version: u8 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !matches!(area, 60 | 61) {
        return None;
    }
    Some((area, x, z, version))
}

fn tile_world_origin(x: u8, z: u8, level: u8) -> Vec3 {
    let scale = (1u32 << level) as f32;
    let coord = |c: u8| ((c as f32 + 0.5) * scale - 0.5) * 256.0;
    Vec3::new(coord(x), 0.0, coord(z))
}

fn ms_since(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

enum ModelFile {
    Path(String),
    /// A DS2 map piece, by its key in the map's split binder.
    Piece(String),
}

struct MapModel {
    layer: u32,
    file: ModelFile,
}

/// The unique models a map's parts use.
#[derive(Default)]
struct ModelList {
    list: Vec<MapModel>,
    /// By layer and lowercase model name.
    index: FxHashMap<(u32, String), usize>,
}

impl ModelList {
    fn key(part: &MsbPart) -> (u32, String) {
        (part.layer, part.model_name.to_ascii_lowercase())
    }

    fn index_of(&self, part: &MsbPart) -> Option<usize> {
        self.index.get(&Self::key(part)).copied()
    }

    fn insert(&mut self, key: (u32, String), file: ModelFile) {
        let layer = key.0;
        self.index.insert(key, self.list.len());
        self.list.push(MapModel { layer, file });
    }

    /// Adds the models on `layers` that `resolve` finds a file for.
    ///
    /// Enemies stay markers: unpacking 50 character binders just to see where
    /// they stand is slow. Collisions aren't drawn.
    fn add_files(
        &mut self,
        parts: &[MsbPart],
        layers: MapLayers,
        resolve: impl Fn(u32, &str) -> Option<String>,
    ) {
        for part in parts {
            if !layers.has(part.layer)
                || matches!(part.layer, MapLayers::ENEMIES | MapLayers::COLLISIONS)
            {
                continue;
            }
            let key = Self::key(part);
            if self.index.contains_key(&key) {
                continue;
            }
            if let Some(path) = resolve(part.layer, &part.model_name) {
                self.insert(key, ModelFile::Path(path));
            }
        }
    }

    /// Adds the map pieces found in DS2's split binder.
    fn add_pieces(&mut self, parts: &[MsbPart], pieces: &FxHashMap<String, Vec<u8>>) {
        if pieces.is_empty() {
            return;
        }
        for part in parts.iter().filter(|p| p.layer == MapLayers::MAP_PIECES) {
            let key = Self::key(part);
            if pieces.contains_key(&key.1) && !self.index.contains_key(&key) {
                let file = ModelFile::Piece(key.1.clone());
                self.insert(key, file);
            }
        }
    }

    /// Every model's file, in list order: one sorted parallel batch read,
    /// plus the `pieces` read before.
    fn read(
        &self,
        source: &dyn Source,
        mut pieces: FxHashMap<String, Vec<u8>>,
    ) -> Vec<Result<Vec<u8>>> {
        let paths: Vec<&str> = self
            .list
            .iter()
            .filter_map(|model| match &model.file {
                ModelFile::Path(path) => Some(path.as_str()),
                ModelFile::Piece(_) => None,
            })
            .collect();
        let mut read = source.read_batch(&paths).into_iter();
        self.list
            .iter()
            .map(|model| match &model.file {
                ModelFile::Path(_) => read
                    .next()
                    .unwrap_or_else(|| Err(anyhow::anyhow!("missing read"))),
                ModelFile::Piece(name) => pieces
                    .remove(name)
                    .with_context(|| format!("{name} missing from the map binder")),
            })
            .collect()
    }
}

/// The file names of a DS2 map's pieces. DS2 keeps them in one split binder:
/// `m0000.flv.dcx` in `/model/map/m10_04_00_00.mapbhd` + `.mapbdt`.
fn piece_files(parts: &[MsbPart]) -> FxHashSet<String> {
    parts
        .iter()
        .filter(|p| p.layer == MapLayers::MAP_PIECES)
        .map(|p| format!("{}.flv.dcx", p.model_name.to_ascii_lowercase()))
        .collect()
}

struct LoadedMesh {
    mesh: MapMesh,
    /// The stem of its albedo texture, at full detail.
    albedo: Option<String>,
}

/// A model file's drawable meshes; `None` when it isn't a readable model.
fn load_meshes(
    raw: &[u8],
    layer: u32,
    detail: MapDetail,
    matbins: Option<&HashMap<String, String>>,
) -> Option<Vec<LoadedMesh>> {
    with_flver(raw, |flver| {
        let meshes = match detail {
            MapDetail::Simplified => Flver::parse_geometry_only(flver, true)
                .ok()?
                .meshes
                .into_iter()
                .filter(|m| !m.triangles.is_empty())
                .filter_map(|m| {
                    let mesh = map_mesh(m.positions, Vec::new(), m.triangles, layer)?;
                    Some(LoadedMesh { mesh, albedo: None })
                })
                .collect(),
            MapDetail::FullRes { .. } => Flver::parse(flver)
                .ok()?
                .meshes
                .into_iter()
                .filter_map(|m| full_mesh(m, layer, matbins))
                .collect(),
        };
        Some(meshes)
    })
}

fn full_mesh(
    mesh: Mesh,
    layer: u32,
    matbins: Option<&HashMap<String, String>>,
) -> Option<LoadedMesh> {
    let material = texture_stem(&mesh.mtd);
    if mesh.triangles.is_empty() || !is_opaque(&material) {
        return None;
    }
    let (positions, uvs) = usable_vertices(&mesh)?;
    let albedo = named_albedo(&mesh.textures)
        .or_else(|| matbins.and_then(|m| m.get(&material).cloned()))
        .or_else(|| any_color(&mesh.textures));
    let mesh = map_mesh(positions, uvs, mesh.triangles, layer)?;
    Some(LoadedMesh { mesh, albedo })
}

/// `None` for objects past [`MAX_OBJECT_SIZE`].
fn map_mesh(
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    triangles: Vec<[u32; 3]>,
    layer: u32,
) -> Option<MapMesh> {
    let aabb = aabb_of_positions(&positions);
    if layer == MapLayers::OBJECTS && (aabb.1 - aabb.0).length() > MAX_OBJECT_SIZE {
        return None;
    }
    Some(MapMesh {
        positions,
        uvs,
        triangles,
        aabb,
        texture: None,
        layer,
    })
}

/// DS2 embeds invisible shadow-caster proxy meshes (`Shadow.mtd`,
/// `Shadow_Alp_1bit.mtd`) and additive light-shaft cards (`_Add.mtd`) that
/// aren't opaque scene geometry.
fn is_opaque(material: &str) -> bool {
    !(material == "shadow" || material.starts_with("shadow_") || material.ends_with("_add"))
}

type Vertices = (Vec<[f32; 3]>, Vec<[f32; 2]>);

/// Positions and texture coordinates, unless a position is broken.
fn usable_vertices(mesh: &Mesh) -> Option<Vertices> {
    let mut positions = Vec::with_capacity(mesh.vertices.len());
    let mut uvs = Vec::with_capacity(mesh.vertices.len());
    for v in &mesh.vertices {
        let p = v.position;
        if !(p.is_finite() && p.abs().max_element() < 10_000.0) {
            return None;
        }
        positions.push(p.to_array());
        uvs.push(v.uv);
    }
    Some((positions, uvs))
}

/// The diffuse/albedo texture of a material's (kind, path) list.
fn named_albedo(textures: &[(String, String)]) -> Option<String> {
    textures
        .iter()
        .find(|(kind, path)| {
            !path.is_empty() && (kind.contains("Diffuse") || kind.contains("Albedo"))
        })
        .map(|(_, path)| texture_stem(path))
}

/// The first texture of a material that isn't a mask. Masks blend layers of
/// ground, one per color channel, and look bright red and purple.
fn any_color(textures: &[(String, String)]) -> Option<String> {
    textures
        .iter()
        .find(|(kind, path)| !path.is_empty() && !kind.contains("Mask"))
        .map(|(_, path)| texture_stem(path))
}

/// The meshes of all models, their albedos, and each model's range.
type Flattened = (Vec<MapMesh>, Vec<Option<String>>, Vec<Range<usize>>);

fn flatten(models: Vec<Vec<LoadedMesh>>) -> Flattened {
    let mut meshes = Vec::new();
    let mut albedos = Vec::new();
    let mut ranges = Vec::with_capacity(models.len());
    for model in models {
        let start = meshes.len();
        for loaded in model {
            meshes.push(loaded.mesh);
            albedos.push(loaded.albedo);
        }
        ranges.push(start..meshes.len());
    }
    (meshes, albedos, ranges)
}

/// Readable names and boss marks for enemy models.
struct EnemyNames {
    title: Title,
    /// By lowercase model name.
    known: FxHashMap<String, (String, bool)>,
}

impl EnemyNames {
    /// A model's boss encounter names it, else its first named one.
    fn new(title: Title, enemies: &[Enemy]) -> Self {
        let mut known: FxHashMap<String, (String, bool)> = FxHashMap::default();
        for e in enemies {
            let name = e.name();
            if name == e.model() {
                continue;
            }
            known
                .entry(e.model().to_ascii_lowercase())
                .and_modify(|(existing, boss)| {
                    if e.boss && !*boss {
                        *existing = name.clone();
                        *boss = true;
                    }
                })
                .or_insert((name, e.boss));
        }
        Self { title, known }
    }

    fn get(&self, model: &str) -> (String, bool) {
        let lower = model.to_ascii_lowercase();
        self.known
            .get(&lower)
            .cloned()
            .or_else(|| {
                let chr = lower.strip_prefix('c')?.parse().ok()?;
                Some((self.title.character_name(chr)?.to_owned(), false))
            })
            .unwrap_or_else(|| (model.to_owned(), false))
    }
}

/// Parts placed in the world.
struct Placed {
    instances: Vec<MapInstance>,
    enemies: Vec<MapEnemy>,
    triangles: usize,
    /// Around the map pieces, infinite without any.
    pieces: (Vec3, Vec3),
}

impl Placed {
    /// `meshes_of` finds a part's model in `meshes`; the enemies' marker is
    /// added to them.
    fn new(
        parts: Vec<MsbPart>,
        meshes: &mut Vec<MapMesh>,
        names: &EnemyNames,
        meshes_of: impl Fn(&MsbPart) -> Option<Range<usize>>,
    ) -> Self {
        let marker = meshes.len();
        meshes.push(unit_box_mesh(MapLayers::ENEMIES));
        let mut placed = Self {
            instances: Vec::with_capacity(parts.len()),
            enemies: Vec::new(),
            triangles: 0,
            pieces: EMPTY_BOUNDS,
        };
        for part in parts {
            if part.layer == MapLayers::ENEMIES {
                placed.enemy(part, marker, &meshes[marker], names);
            } else if let Some(range) = meshes_of(&part) {
                placed.model(&part, range.start, &meshes[range]);
            }
        }
        placed
    }

    fn enemy(&mut self, part: MsbPart, marker: usize, mesh: &MapMesh, names: &EnemyNames) {
        // Skip invisible player-rig / dummy utility characters.
        if ["c0000", "c1000"]
            .iter()
            .any(|dummy| part.model_name.eq_ignore_ascii_case(dummy))
        {
            return;
        }
        let (display_name, is_boss) = names.get(&part.model_name);
        let transform = msb_transform(part.position, part.rotation_deg, Vec3::ONE);
        self.instances.push(MapInstance {
            mesh: marker,
            layer: MapLayers::ENEMIES,
            transform,
            world_aabb: transform_aabb(mesh.aabb, transform),
            color: if is_boss {
                [0.96, 0.72, 0.24, 1.0]
            } else {
                layer_color(MapLayers::ENEMIES)
            },
            name: part.name.clone(),
        });
        self.enemies.push(MapEnemy {
            name: part.name,
            model_name: part.model_name,
            display_name,
            is_boss,
            position: part.position,
            rotation_deg: part.rotation_deg,
        });
    }

    /// `meshes` are the part's, `first` the index of the first one.
    fn model(&mut self, part: &MsbPart, first: usize, meshes: &[MapMesh]) {
        let transform = msb_transform(part.position, part.rotation_deg, part.scale);
        let color = layer_color(part.layer);
        for (i, mesh) in meshes.iter().enumerate() {
            let world_aabb = transform_aabb(mesh.aabb, transform);
            if part.layer == MapLayers::MAP_PIECES {
                self.pieces = union(self.pieces, world_aabb);
            }
            self.triangles += mesh.triangles.len();
            self.instances.push(MapInstance {
                mesh: first + i,
                layer: part.layer,
                transform,
                world_aabb,
                color,
                name: part.name.clone(),
            });
        }
    }

    /// Around the map pieces, else everything placed, else 20 m of nothing.
    fn bounds(&self) -> (Vec3, Vec3) {
        if self.pieces.0.x.is_finite() {
            return self.pieces;
        }
        let all = self
            .instances
            .iter()
            .fold(EMPTY_BOUNDS, |bounds, i| union(bounds, i.world_aabb));
        if all.0.x.is_finite() {
            all
        } else {
            (Vec3::splat(-10.0), Vec3::splat(10.0))
        }
    }
}

const EMPTY_BOUNDS: (Vec3, Vec3) = (Vec3::INFINITY, Vec3::NEG_INFINITY);

fn union(a: (Vec3, Vec3), b: (Vec3, Vec3)) -> (Vec3, Vec3) {
    (a.0.min(b.0), a.1.max(b.1))
}

#[inline]
fn aabb_of_positions(positions: &[[f32; 3]]) -> (Vec3, Vec3) {
    if positions.is_empty() {
        return (Vec3::ZERO, Vec3::ZERO);
    }
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for &p in positions {
        let v = Vec3::from_array(p);
        min = min.min(v);
        max = max.max(v);
    }
    (min, max)
}

#[inline]
fn layer_color(layer: u32) -> [f32; 4] {
    match layer {
        MapLayers::MAP_PIECES => [0.70, 0.72, 0.75, 1.0],
        MapLayers::OBJECTS => [0.84, 0.68, 0.42, 1.0],
        MapLayers::ENEMIES => [0.88, 0.34, 0.32, 1.0],
        MapLayers::COLLISIONS => [0.35, 0.76, 0.62, 0.85],
        _ => [0.65, 0.68, 0.72, 1.0],
    }
}

#[cfg(test)]
mod tests {
    use super::{
        EnemyNames, LoadedMesh, ModelFile, ModelList, MsbPart, Placed, any_color,
        covering_overworld_tiles, flatten, full_mesh, is_opaque, map_mesh, named_albedo,
        piece_files,
    };
    use crate::map3d::{MapLayers, MapMesh};
    use crate::{Enemy, Source, Title};
    use rustc_hash::FxHashMap;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use veyveytool_viewport::Mesh;
    use veyveytool_viewport::glam::Vec3;

    fn part(layer: u32, model: &str, x: f32) -> MsbPart {
        MsbPart {
            name: format!("{model}_part"),
            layer,
            model_name: model.into(),
            position: Vec3::new(x, 0.0, 0.0),
            rotation_deg: Vec3::ZERO,
            scale: Vec3::splat(2.0),
        }
    }

    /// One triangle, `size` meters along X.
    fn triangle(size: f32, layer: u32) -> MapMesh {
        let positions = vec![[0.0; 3], [size, 0.0, 0.0], [0.0, 1.0, 0.0]];
        map_mesh(positions, Vec::new(), vec![[0, 1, 2]], layer).unwrap()
    }

    fn enemy(chr: u32, name: &str, boss: bool) -> Enemy {
        Enemy {
            id: 0,
            npc_param: None,
            think_param: None,
            behavior_variation: None,
            chr,
            names: vec![name.into()],
            alias: None,
            boss,
            battle_ids: Vec::new(),
        }
    }

    const PIECES: u32 = MapLayers::MAP_PIECES;
    const OBJECTS: u32 = MapLayers::OBJECTS;

    /// Answers a path with its own bytes.
    struct Echo;

    impl Source for Echo {
        fn read(&self, path: &str) -> anyhow::Result<Vec<u8>> {
            Ok(path.into())
        }
        fn list(&self, _: &str) -> Vec<String> {
            Vec::new()
        }
        fn exists(&self, _: &str) -> bool {
            true
        }
    }

    #[test]
    fn each_model_on_a_shown_layer_is_loaded_once() {
        let parts = [
            part(PIECES, "m2000", 0.0),
            part(MapLayers::ENEMIES, "c2000", 0.0),
            part(OBJECTS, "o1000", 0.0),
            part(PIECES, "M2000", 5.0),
            part(PIECES, "missing", 0.0),
            part(MapLayers::COLLISIONS, "h1000", 0.0),
        ];
        let asked = RefCell::new(Vec::new());
        let resolve = |_: u32, model: &str| {
            asked.borrow_mut().push(model.to_owned());
            (model != "missing").then(|| format!("/{model}"))
        };
        let mut models = ModelList::default();
        models.add_files(&parts, MapLayers(u32::MAX), resolve);
        assert_eq!(*asked.borrow(), ["m2000", "o1000", "missing"]);
        assert_eq!(models.index_of(&parts[3]), Some(0));
        assert_eq!(models.index_of(&parts[2]), Some(1));
        assert_eq!(models.index_of(&parts[4]), None);
        let mut pieces_only = ModelList::default();
        pieces_only.add_files(&parts, MapLayers(PIECES), resolve);
        assert_eq!(pieces_only.list.len(), 1);
    }

    #[test]
    fn binder_pieces_and_files_come_back_in_list_order() {
        let parts = [
            part(PIECES, "M0001", 0.0),
            part(OBJECTS, "o1", 0.0),
            part(PIECES, "m0002", 0.0),
            part(OBJECTS, "o2", 0.0),
            part(PIECES, "m0001", 0.0),
        ];
        assert!(piece_files(&parts).contains("m0001.flv.dcx"));
        assert_eq!(piece_files(&parts).len(), 2);
        let mut models = ModelList::default();
        models.add_files(&parts, MapLayers(u32::MAX), |layer, model| {
            (layer == OBJECTS).then(|| model.to_owned())
        });
        let pieces = FxHashMap::from_iter([("m0001".to_owned(), b"piece".to_vec())]);
        models.add_pieces(&parts, &pieces);
        // m0002 isn't in the binder.
        assert_eq!(models.index_of(&parts[2]), None);
        assert!(matches!(&models.list[2].file, ModelFile::Piece(name) if name == "m0001"));
        let read: Vec<_> = models
            .read(&Echo, pieces)
            .into_iter()
            .map(Result::unwrap)
            .collect();
        assert_eq!(read, [&b"o1"[..], b"o2", b"piece"]);
        assert!(models.read(&Echo, FxHashMap::default())[2].is_err());
    }

    fn flver_mesh(mtd: &str, positions: &[Vec3]) -> Mesh {
        let mut mesh = Mesh {
            mtd: mtd.into(),
            triangles: vec![[0, 1, 2]],
            ..Mesh::default()
        };
        mesh.vertices.resize_with(positions.len(), Default::default);
        for (v, p) in mesh.vertices.iter_mut().zip(positions) {
            v.position = *p;
            v.uv = [p.x, 0.5];
        }
        mesh
    }

    #[test]
    fn invisible_broken_and_empty_meshes_are_dropped() {
        let corners = [Vec3::ZERO, Vec3::X, Vec3::Y];
        let load = |mesh, layer| full_mesh(mesh, layer, None);
        let stone = load(flver_mesh("N:\\Stone.mtd", &corners), PIECES).unwrap();
        assert_eq!(stone.mesh.uvs[1], [1.0, 0.5]);
        assert_eq!(stone.mesh.aabb, (Vec3::ZERO, Vec3::new(1.0, 1.0, 0.0)));
        assert!(load(flver_mesh("a\\Shadow.mtd", &corners), PIECES).is_none());
        for broken in [f32::NAN, f32::INFINITY, -20_000.0] {
            let corners = [Vec3::ZERO, Vec3::X * broken, Vec3::Y];
            assert!(load(flver_mesh("stone", &corners), PIECES).is_none());
        }
        let mut empty = flver_mesh("stone", &corners);
        empty.triangles.clear();
        assert!(load(empty, PIECES).is_none());
        // Only objects have a size limit.
        let wide = [Vec3::ZERO, Vec3::X * 200.0, Vec3::Y];
        assert!(load(flver_mesh("sky", &wide), OBJECTS).is_none());
        assert!(load(flver_mesh("sky", &wide), PIECES).is_some());
        assert!(is_opaque("m_shadowstone") && !is_opaque("shadow_alp_1bit"));
        assert!(!is_opaque("m_light_add"));
    }

    #[test]
    fn the_albedo_is_picked_by_kind_then_matbin_then_order() {
        let texture = |kind: &str, path: &str| (kind.to_owned(), path.to_owned());
        let textures = [
            texture("g_Bumpmap", "N:\\tex\\Wall_n.tga"),
            texture("g_Diffuse", ""),
            texture("g_DiffuseTexture2", "N:\\tex\\Wall_a.tga"),
        ];
        assert_eq!(named_albedo(&textures).unwrap(), "wall_a");
        assert_eq!(named_albedo(&textures[..2]), None);
        assert_eq!(any_color(&textures).unwrap(), "wall_n");
        assert_eq!(any_color(&textures[1..2]), None);
        let matbins = HashMap::from([("aeg099".to_owned(), "aet099_a".to_owned())]);
        let corners = [Vec3::ZERO, Vec3::X, Vec3::Y];
        let albedo = |mtd, textures: &[(String, String)]| {
            let mut mesh = flver_mesh(mtd, &corners);
            mesh.textures = textures.to_vec();
            full_mesh(mesh, PIECES, Some(&matbins)).unwrap().albedo
        };
        let known = "N:\\mat\\AEG099.matxml";
        assert_eq!(albedo(known, &[]).as_deref(), Some("aet099_a"));
        assert_eq!(albedo("other.matxml", &[]), None);
        // Elden Ring's ground names only its mask; the colors are in the matbin.
        let ground = [
            texture("Texture2D_1_AlbedoMap_1", ""),
            texture("Texture2D_0_Mask3Map_2", "N:\\tex\\AET501_400_3m.tif"),
        ];
        assert_eq!(albedo(known, &ground).as_deref(), Some("aet099_a"));
        assert_eq!(albedo("other.matxml", &ground), None);
    }

    #[test]
    fn every_model_keeps_its_range_even_when_unreadable() {
        let loaded = |albedo: &str| LoadedMesh {
            mesh: triangle(1.0, PIECES),
            albedo: Some(albedo.into()),
        };
        let models = vec![
            vec![loaded("a"), loaded("b")],
            Vec::new(),
            vec![loaded("c")],
        ];
        let (meshes, albedos, ranges) = flatten(models);
        assert_eq!((meshes.len(), albedos.len()), (3, 3));
        assert_eq!(ranges, [0..2, 2..2, 2..3]);
        assert_eq!(albedos[2].as_deref(), Some("c"));
    }

    #[test]
    fn a_boss_encounter_names_the_model() {
        let enemies = [
            enemy(2240, "Capra Demon", false),
            enemy(2240, "Capra Demon (boss)", true),
            enemy(2240, "Capra Demon (late)", true),
        ];
        let names = EnemyNames::new(Title::DarkSoulsRemastered, &enemies);
        assert_eq!(names.get("C2240"), ("Capra Demon (boss)".into(), true));
        assert_eq!(names.get("c2500"), ("Hollow".into(), false));
        assert_eq!(names.get("c9998"), ("c9998".into(), false));
        assert_eq!(names.get("x"), ("x".into(), false));
    }

    #[test]
    fn parts_are_placed_and_the_pieces_bound_the_map() {
        let mut meshes = vec![triangle(1.0, PIECES), triangle(3.0, PIECES)];
        meshes.push(triangle(1.0, OBJECTS));
        let names = EnemyNames::new(Title::DarkSoulsRemastered, &[enemy(2240, "Capra", true)]);
        let parts = vec![
            part(PIECES, "m1", 10.0),
            part(OBJECTS, "o1", 500.0),
            part(OBJECTS, "gone", 0.0),
            part(MapLayers::ENEMIES, "c2240", 7.0),
            part(MapLayers::ENEMIES, "C1000", 0.0),
        ];
        let placed = Placed::new(parts, &mut meshes, &names, |p| match &*p.model_name {
            "m1" => Some(0..2),
            "o1" => Some(2..3),
            _ => None,
        });
        let used: Vec<_> = placed.instances.iter().map(|i| i.mesh).collect();
        assert_eq!(used, [0, 1, 2, 3]);
        assert_eq!(meshes[3].layer, MapLayers::ENEMIES);
        assert_eq!(placed.triangles, 3);
        let max = Vec3::new(10.0 + 3.0 * 2.0, 2.0, 0.0);
        assert_eq!(placed.bounds(), (Vec3::X * 10.0, max));
        let [capra] = &placed.enemies[..] else {
            panic!("{} enemies", placed.enemies.len());
        };
        assert_eq!((&*capra.display_name, capra.is_boss), ("Capra", true));
        // Markers keep their size whatever the part's scale.
        let (lo, hi) = placed.instances[3].world_aabb;
        assert!((hi - lo - Vec3::new(1.0, 1.8, 1.0)).length() < 1e-5);
    }

    #[test]
    fn a_map_without_pieces_is_bounded_by_what_there_is() {
        let names = EnemyNames::new(Title::DarkSouls3, &[]);
        let bounds = |parts| {
            let mut meshes = vec![triangle(1.0, OBJECTS)];
            Placed::new(parts, &mut meshes, &names, |_| Some(0..1)).bounds()
        };
        let object = bounds(vec![part(OBJECTS, "o1", 4.0)]);
        assert_eq!(object, (Vec3::X * 4.0, Vec3::new(6.0, 2.0, 0.0)));
        let nothing = bounds(Vec::new());
        assert_eq!(nothing, (Vec3::splat(-10.0), Vec3::splat(10.0)));
    }

    #[test]
    fn covering_overworld_tiles_shift_parent_frames_into_child_tiles() {
        // Castle Sol (m60_51_57_00) sits inside m60_25_28_01 (-128, 0, -128)
        // and m60_12_14_02 (-384, 0, +128).
        assert_eq!(
            covering_overworld_tiles("m60_51_57_00"),
            vec![
                ("m60_25_28_01".to_owned(), Vec3::new(-128.0, 0.0, -128.0)),
                ("m60_12_14_02".to_owned(), Vec3::new(-384.0, 0.0, 128.0)),
            ]
        );
        // Alternate-state tiles (_10) map to _11 and _12; DLC (m61) works too.
        assert_eq!(
            covering_overworld_tiles("m60_45_36_10"),
            vec![
                ("m60_22_18_11".to_owned(), Vec3::new(-128.0, 0.0, 128.0)),
                ("m60_11_09_12".to_owned(), Vec3::new(128.0, 0.0, 384.0)),
            ]
        );
        assert_eq!(
            covering_overworld_tiles("m61_44_40_00"),
            vec![
                ("m61_22_20_01".to_owned(), Vec3::new(128.0, 0.0, 128.0)),
                ("m61_11_10_02".to_owned(), Vec3::new(384.0, 0.0, 384.0)),
            ]
        );
        // Medium/large tiles and legacy dungeons have no covering parents.
        assert!(covering_overworld_tiles("m60_25_28_01").is_empty());
        assert!(covering_overworld_tiles("m60_12_14_02").is_empty());
        assert!(covering_overworld_tiles("m10_00_00_00").is_empty());
    }

    #[test]
    #[ignore = "scans installed game archives"]
    fn audit_installed_maps() {
        use crate::Catalog;
        use crate::map3d::MapDetail;
        use rustc_hash::FxHashSet;
        use std::time::Instant;

        let layers = MapLayers(MapLayers::MAP_PIECES | MapLayers::OBJECTS | MapLayers::ENEMIES);
        for (title, dir) in Title::installed() {
            if !matches!(
                title,
                Title::DarkSoulsRemastered
                    | Title::DarkSouls2Scholar
                    | Title::DarkSouls3
                    | Title::EldenRing
            ) {
                continue;
            }
            let cat = Catalog::open_as(title, &dir).unwrap();
            let mut drawn_parts = 0usize;
            let mut small_tile_parts = 0usize;
            let mut small_tile_parent_parts = 0usize;
            let mut instances = 0usize;
            let mut triangles = 0usize;
            for map in cat.maps().iter() {
                let Ok(scene) = cat.load_map_scene(&map.id, MapDetail::Simplified, layers) else {
                    continue;
                };
                let names: FxHashSet<&str> = scene
                    .instances
                    .iter()
                    .filter(|i| i.layer != MapLayers::ENEMIES)
                    .map(|i| i.name.as_str())
                    .collect();
                drawn_parts += names.len();
                instances += scene.instances.len();
                triangles += scene.stats.triangles;
                if title == Title::EldenRing && !covering_overworld_tiles(&map.id).is_empty() {
                    let prefix = format!("{}-", map.id);
                    small_tile_parts += names.len();
                    small_tile_parent_parts += names
                        .iter()
                        .filter(|n| {
                            n.get(..prefix.len())
                                .is_some_and(|head| head.eq_ignore_ascii_case(&prefix))
                        })
                        .count();
                }
            }
            println!(
                "{}: maps={} drawn_parts={drawn_parts} instances={instances} tris={triangles}",
                title.label(),
                cat.maps().len()
            );
            if title == Title::EldenRing {
                println!(
                    "  ER small overworld tiles: drawn_parts={small_tile_parts} (from_covering_tiles={small_tile_parent_parts})"
                );
                let t0 = Instant::now();
                let scene = cat
                    .load_map_scene(
                        "m60_51_57_00",
                        MapDetail::FullRes { max_texture: 512 },
                        layers,
                    )
                    .unwrap();
                let names: FxHashSet<&str> = scene
                    .instances
                    .iter()
                    .filter(|i| i.layer != MapLayers::ENEMIES)
                    .map(|i| i.name.as_str())
                    .collect();
                assert!(
                    !scene.instances.iter().any(|i| i.name.contains("m515704")),
                    "shadow-only stand-in m515704 must not be drawn"
                );
                assert!(
                    names.iter().any(|n| n.starts_with("m60_51_57_00-AEG030_")),
                    "Castle Sol architecture from covering tiles must be present"
                );
                println!(
                    "  Castle Sol (m60_51_57_00) FullRes: {:.1}ms meshes={} inst={} parts={} tris={}",
                    t0.elapsed().as_secs_f64() * 1000.0,
                    scene.meshes.len(),
                    scene.instances.len(),
                    names.len(),
                    scene.stats.triangles
                );
            }
        }
    }
}
