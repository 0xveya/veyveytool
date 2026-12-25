//! Fast 3D map/environment scene loader (inspired by Smithbox's Map Editor and
//! SoulsFormats' MSB1/3/E layouts).
//!
//! Unpacks a map's `.msb`/`.msb.dcx` placements and regions, deduplicates
//! referenced models, reads all archives in one `(archive, offset)`-sorted
//! parallel batch via [`Source::read_batch`], and parses FLVERs either in
//! ultra-fast [`MapDetail::Simplified`] mode (`Flver::parse_geometry_only`) or
//! [`MapDetail::FullRes`] mode with parallel mip-capped DDS texture decoding.
use std::sync::Arc;
use veyveytool_textures::Texture;
use veyveytool_viewport::glam::{Mat4, Vec3};

/// Smithbox-inspired bitmask of toggleable 3D map layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapLayers(pub u32);

impl MapLayers {
    pub const MAP_PIECES: u32 = 1 << 0;
    pub const OBJECTS: u32 = 1 << 1;
    pub const ENEMIES: u32 = 1 << 2;
    pub const COLLISIONS: u32 = 1 << 3;
    pub const REGIONS: u32 = 1 << 4;
    pub const WIREFRAME: u32 = 1 << 5;
    pub const GRID: u32 = 1 << 6;

    pub const DEFAULT: Self = Self(Self::MAP_PIECES | Self::OBJECTS | Self::ENEMIES | Self::GRID);

    #[inline]
    pub const fn has(self, flag: u32) -> bool {
        (self.0 & flag) != 0
    }

    #[inline]
    pub fn toggle(&mut self, flag: u32) {
        self.0 ^= flag;
    }

    #[inline]
    pub fn set(&mut self, flag: u32, on: bool) {
        if on {
            self.0 |= flag;
        } else {
            self.0 &= !flag;
        }
    }
}

impl Default for MapLayers {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Geometry & texture fidelity for 3D map loading.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MapDetail {
    /// Instant geometry-only load: lowest-detail LOD positions + triangles,
    /// flat layer-colored shading, zero texture decompression.
    #[default]
    Simplified,
    /// Full FLVER geometry (LOD0) with UVs and parallel mip-capped DDS textures.
    FullRes { max_texture: u32 },
}

#[derive(Clone, Debug)]
pub struct MapInfo {
    /// Canonical map id such as `m10_01_00_00`.
    pub id: String,
    /// Readable name such as "Undead Burg / Undead Parish", when known.
    pub name: Option<String>,
    /// Game-relative path to the MSB file.
    pub path: String,
}

/// Lightweight 2D footprint and named placements read from a single MSB,
/// without loading FLVER meshes or textures.
#[derive(Clone, Debug)]
pub struct MapFootprint {
    pub id: String,
    pub name: Option<String>,
    /// `(x, z)` positions of map pieces, collisions, objects and enemies.
    pub points: Vec<[f32; 2]>,
    /// Named characters/enemies `(display_name, is_boss, [x, y, z])`.
    pub enemies: Vec<(String, bool, [f32; 3])>,
    /// Regions `(name, [x, y, z])`.
    pub regions: Vec<(String, [f32; 3])>,
}

#[derive(Clone, Debug)]
pub struct MapMesh {
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub triangles: Vec<[u32; 3]>,
    pub aabb: (Vec3, Vec3),
    pub texture: Option<Arc<Texture>>,
    pub layer: u32,
}

#[derive(Clone, Debug)]
pub struct MapInstance {
    pub mesh: usize,
    pub layer: u32,
    pub transform: Mat4,
    pub world_aabb: (Vec3, Vec3),
    pub color: [f32; 4],
    pub name: String,
}

mod region;
pub use region::{MapRegion, RegionKind, RegionShape};

/// Project a 3D game-space segment into 2D viewport pixels, clipping against the
/// near plane (`w > 0.01`) so edges crossing behind the camera stay well-behaved.
/// Returns `((x0, y0), (x1, y1), min_ndc_z)`.
pub fn project_segment(
    vp: Mat4,
    viewport: [f32; 2],
    a: Vec3,
    b: Vec3,
) -> Option<([f32; 2], [f32; 2], f32)> {
    const W_MIN: f32 = 0.01;
    let mut ca = vp * a.extend(1.0);
    let mut cb = vp * b.extend(1.0);
    if ca.w <= W_MIN && cb.w <= W_MIN {
        return None;
    }
    if ca.w <= W_MIN {
        let t = (W_MIN - ca.w) / (cb.w - ca.w);
        ca = ca + (cb - ca) * t;
    } else if cb.w <= W_MIN {
        let t = (W_MIN - cb.w) / (ca.w - cb.w);
        cb = cb + (ca - cb) * t;
    }
    let na = ca.truncate() / ca.w;
    let nb = cb.truncate() / cb.w;
    if (na.z < 0.0 && nb.z < 0.0) || (na.z > 1.0 && nb.z > 1.0) {
        return None;
    }
    if (na.x < -1.1 && nb.x < -1.1)
        || (na.x > 1.1 && nb.x > 1.1)
        || (na.y < -1.1 && nb.y < -1.1)
        || (na.y > 1.1 && nb.y > 1.1)
    {
        return None;
    }
    let [w, h] = viewport;
    let p0 = [(na.x * 0.5 + 0.5) * w, (0.5 - na.y * 0.5) * h];
    let p1 = [(nb.x * 0.5 + 0.5) * w, (0.5 - nb.y * 0.5) * h];
    Some((p0, p1, na.z.min(nb.z).clamp(0.0, 1.0)))
}

fn dist_sq_point_segment_2d(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> (f32, f32) {
    let abx = b[0] - a[0];
    let aby = b[1] - a[1];
    let len_sq = abx * abx + aby * aby;
    let t = if len_sq > 1e-6 {
        (((p[0] - a[0]) * abx + (p[1] - a[1]) * aby) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = p[0] - (a[0] + abx * t);
    let dy = p[1] - (a[1] + aby * t);
    (dx * dx + dy * dy, t)
}

#[derive(Clone, Debug)]
pub struct MapEnemy {
    pub name: String,
    pub model_name: String,
    pub display_name: String,
    pub is_boss: bool,
    pub position: Vec3,
    pub rotation_deg: Vec3,
}

#[derive(Clone, Debug, Default)]
pub struct MapLoadStats {
    pub msb_ms: f64,
    pub io_ms: f64,
    pub parse_ms: f64,
    pub texture_ms: f64,
    pub total_ms: f64,
    pub unique_models: usize,
    pub instances: usize,
    pub triangles: usize,
    pub enemies: usize,
    pub regions: usize,
}

#[derive(Clone, Debug)]
pub struct MapScene {
    pub map_id: String,
    pub detail: MapDetail,
    pub meshes: Vec<MapMesh>,
    pub instances: Vec<MapInstance>,
    pub enemies: Vec<MapEnemy>,
    pub regions: Vec<MapRegion>,
    pub bounds: (Vec3, Vec3),
    pub stats: MapLoadStats,
}

impl MapScene {
    /// The nearest surface a game-space ray hits among instances on `layers`,
    /// ignoring anything outside `[clip_below, clip_above]`. Returns the
    /// distance along `dir` (which need not be normalized).
    pub fn raycast(
        &self,
        origin: Vec3,
        dir: Vec3,
        layers: u32,
        clip_below: Option<f32>,
        clip_above: Option<f32>,
    ) -> Option<f32> {
        let mut candidates: Vec<(f32, usize)> = self
            .instances
            .iter()
            .enumerate()
            .filter(|(_, inst)| {
                inst.layer & layers != 0
                    && inst.layer != MapLayers::ENEMIES
                    && clip_above.is_none_or(|y| inst.world_aabb.0.y <= y)
                    && clip_below.is_none_or(|y| inst.world_aabb.1.y >= y)
            })
            .filter_map(|(i, inst)| ray_aabb(origin, dir, inst.world_aabb).map(|t| (t, i)))
            .collect();
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut best = f32::INFINITY;
        for (enter, index) in candidates {
            if enter > best {
                break;
            }
            let inst = &self.instances[index];
            let Some(mesh) = self.meshes.get(inst.mesh) else {
                continue;
            };
            let inverse = inst.transform.inverse();
            let local_origin = inverse.transform_point3(origin);
            let local_dir = inverse.transform_vector3(dir);
            for &[a, b, c] in &mesh.triangles {
                let (Some(a), Some(b), Some(c)) = (
                    mesh.positions.get(a as usize),
                    mesh.positions.get(b as usize),
                    mesh.positions.get(c as usize),
                ) else {
                    continue;
                };
                if let Some(t) = ray_triangle(
                    local_origin,
                    local_dir,
                    Vec3::from_array(*a),
                    Vec3::from_array(*b),
                    Vec3::from_array(*c),
                ) && t < best
                    && {
                        let hit_y = (origin + dir * t).y;
                        clip_above.is_none_or(|y| hit_y <= y)
                            && clip_below.is_none_or(|y| hit_y >= y)
                    }
                {
                    best = t;
                }
            }
        }
        best.is_finite().then_some(best)
    }

    /// Hit-test trigger/region wireframe edges in screen space (`cursor` in viewport pixels).
    /// Returns the index of the best region whose wireframe edge lies within `max_dist_px`
    /// of the cursor, preferring gameplay triggers over overlapping ambient/environment boxes.
    pub fn pick_region_edge(
        &self,
        vp: Mat4,
        viewport: [f32; 2],
        cursor: [f32; 2],
        max_dist_px: f32,
    ) -> Option<usize> {
        if viewport[0] <= 1.0 || viewport[1] <= 1.0 || max_dist_px <= 0.0 {
            return None;
        }
        let max_sq = max_dist_px * max_dist_px;
        let mut best: Option<(usize, f32, f32, f32)> = None; // (idx, score_px, volume, z)

        for (idx, reg) in self.regions.iter().enumerate() {
            let mut min_d_sq = f32::INFINITY;
            let mut min_z = 1.0f32;
            for (a, b) in reg.wire_segments() {
                if let Some((p0, p1, z)) = project_segment(vp, viewport, a, b) {
                    let (d_sq, _) = dist_sq_point_segment_2d(cursor, p0, p1);
                    if d_sq < min_d_sq {
                        min_d_sq = d_sq;
                        min_z = z;
                    }
                }
            }
            if min_d_sq > max_sq {
                continue;
            }
            let d_px = min_d_sq.sqrt();
            // Slightly penalize large ambient/environment zones so overlapping
            // boss/hazard/warp/event triggers win when cursors sit near both edges.
            let score = d_px + if reg.kind.is_ambient() { 3.5 } else { 0.0 };
            let vol = reg.approx_volume();
            let better = match best {
                None => true,
                Some((_, b_score, b_vol, b_z)) => {
                    if (score - b_score).abs() < 1.5 {
                        vol < b_vol * 0.9 || ((vol - b_vol).abs() <= b_vol * 0.1 && min_z < b_z)
                    } else {
                        score < b_score
                    }
                }
            };
            if better {
                best = Some((idx, score, vol, min_z));
            }
        }
        best.map(|(idx, _, _, _)| idx)
    }

    /// Remove distant-scenery shells (DS2 wraps maps in kilometers-wide
    /// backdrops) that would enclose the camera and hide the playable area,
    /// and the plain boxes Dark Souls puts around whole levels.
    fn drop_backdrops(&mut self) {
        /// Shells have up to 29 triangles, the simplest real levels 100.
        const SHELL_TRIANGLES: usize = 40;
        let (lo, hi) = self.framing_bounds();
        let limit = ((hi - lo).length() * 4.0).max(800.0);
        let slack = (hi - lo) * 0.2;
        let before = self.instances.len();
        let meshes = &self.meshes;
        self.instances.retain(|i| {
            let (min, max) = i.world_aabb;
            // With a few pieces, one of them may well be the level.
            let shell = || {
                before > 8
                    && min.cmple(lo + slack).all()
                    && max.cmpge(hi - slack).all()
                    && meshes
                        .get(i.mesh)
                        .is_some_and(|m| m.triangles.len() <= SHELL_TRIANGLES)
            };
            i.layer == MapLayers::ENEMIES || ((max - min).length() <= limit && !shell())
        });
        if self.instances.len() == before {
            return;
        }
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for i in self
            .instances
            .iter()
            .filter(|i| i.layer & (MapLayers::MAP_PIECES | MapLayers::OBJECTS) != 0)
        {
            min = min.min(i.world_aabb.0);
            max = max.max(i.world_aabb.1);
        }
        if min.x.is_finite() {
            self.bounds = (min, max);
        }
        self.stats.instances = self.instances.len();
    }

    /// Bounds that frame the bulk of the map, ignoring a few far-flung
    /// pieces (skyboxes, distant backdrops) that would shrink it to a dot.
    pub fn framing_bounds(&self) -> (Vec3, Vec3) {
        let boxes: Vec<(Vec3, Vec3)> = self
            .instances
            .iter()
            .filter(|i| i.layer & (MapLayers::MAP_PIECES | MapLayers::OBJECTS) != 0)
            .map(|i| i.world_aabb)
            .filter(|(lo, hi)| (*hi - *lo).length() < 2_000.0)
            .collect();
        if boxes.len() < 8 {
            return self.bounds;
        }
        let mut lo = Vec3::ZERO;
        let mut hi = Vec3::ZERO;
        for axis in 0..3 {
            let mut mins: Vec<f32> = boxes.iter().map(|b| b.0[axis]).collect();
            let mut maxs: Vec<f32> = boxes.iter().map(|b| b.1[axis]).collect();
            mins.sort_by(f32::total_cmp);
            maxs.sort_by(f32::total_cmp);
            let cut = boxes.len() / 50;
            lo[axis] = mins[cut];
            hi[axis] = maxs[boxes.len() - 1 - cut];
        }
        (lo, hi)
    }
}

/// Distance along the ray to where it enters the box (0 when it starts inside).
fn ray_aabb(origin: Vec3, dir: Vec3, (lo, hi): (Vec3, Vec3)) -> Option<f32> {
    let inv = dir.recip();
    let t1 = (lo - origin) * inv;
    let t2 = (hi - origin) * inv;
    let near = t1.min(t2).max_element().max(0.0);
    let far = t1.max(t2).min_element();
    (near <= far && far.is_finite()).then_some(near)
}

/// Möller–Trumbore, double-sided.
fn ray_triangle(origin: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let e1 = b - a;
    let e2 = c - a;
    let p = dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let s = origin - a;
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = dir.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv;
    (t > 1e-4).then_some(t)
}

/// Convert FromSoftware MSB Euler degrees (Y, Z, X) + translation + scale into a `Mat4`.
#[inline]
pub fn msb_transform(pos: Vec3, rot_deg: Vec3, scale: Vec3) -> Mat4 {
    let rx = rot_deg.x.to_radians();
    let ry = rot_deg.y.to_radians();
    let rz = rot_deg.z.to_radians();
    Mat4::from_translation(pos)
        * Mat4::from_rotation_y(ry)
        * Mat4::from_rotation_z(rz)
        * Mat4::from_rotation_x(rx)
        * Mat4::from_scale(scale)
}

#[inline]
fn transform_aabb(aabb: (Vec3, Vec3), m: Mat4) -> (Vec3, Vec3) {
    let (lo, hi) = aabb;
    let corners = [
        Vec3::new(lo.x, lo.y, lo.z),
        Vec3::new(hi.x, lo.y, lo.z),
        Vec3::new(lo.x, hi.y, lo.z),
        Vec3::new(hi.x, hi.y, lo.z),
        Vec3::new(lo.x, lo.y, hi.z),
        Vec3::new(hi.x, lo.y, hi.z),
        Vec3::new(lo.x, hi.y, hi.z),
        Vec3::new(hi.x, hi.y, hi.z),
    ];
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for c in corners {
        let p = m.transform_point3(c);
        min = min.min(p);
        max = max.max(p);
    }
    (min, max)
}

mod assets;
mod load;
mod msb;

#[cfg(test)]
mod alias_tests {
    use crate::Title;

    #[test]
    fn raycast_hits_the_nearest_surface() {
        use super::*;
        let floor = MapMesh {
            positions: vec![[-1.0, 0.0, -1.0], [1.0, 0.0, -1.0], [0.0, 0.0, 1.0]],
            uvs: Vec::new(),
            triangles: vec![[0, 1, 2]],
            aabb: (Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 0.0, 1.0)),
            texture: None,
            layer: MapLayers::MAP_PIECES,
        };
        let aabb = floor.aabb;
        let instance = |y: f32| {
            let transform = Mat4::from_translation(Vec3::new(0.0, y, 0.0));
            MapInstance {
                mesh: 0,
                layer: MapLayers::MAP_PIECES,
                transform,
                world_aabb: transform_aabb(aabb, transform),
                color: [1.0; 4],
                name: String::new(),
            }
        };
        let scene = MapScene {
            map_id: String::new(),
            detail: MapDetail::Simplified,
            meshes: vec![floor],
            instances: vec![instance(0.0), instance(5.0)],
            enemies: Vec::new(),
            regions: Vec::new(),
            bounds: (Vec3::splat(-1.0), Vec3::splat(6.0)),
            stats: MapLoadStats::default(),
        };
        let down = Vec3::new(0.0, -1.0, 0.0);
        let origin = Vec3::new(0.0, 10.0, 0.0);
        let t = scene.raycast(origin, down, u32::MAX, None, None).unwrap();
        assert!((t - 5.0).abs() < 1e-4);
        let t = scene
            .raycast(origin, down, u32::MAX, None, Some(3.0))
            .unwrap();
        assert!((t - 10.0).abs() < 1e-4);
        assert_eq!(scene.raycast(origin, down, u32::MAX, Some(6.0), None), None);
        assert_eq!(scene.raycast(origin, -down, u32::MAX, None, None), None);
    }

    #[test]
    fn elden_ring_asset_textures_resolve_to_their_pack() {
        assert_eq!(
            super::assets::aet_texture_pack("aet210_012_a").as_deref(),
            Some("/asset/aet/aet210/aet210_012.tpf.dcx")
        );
        assert_eq!(super::assets::aet_texture_pack("systex_dummy"), None);
        assert_eq!(
            super::assets::aet_texture_pack("aat500_furblurnoise_01_a"),
            None
        );
    }

    #[test]
    fn region_kinds_and_edge_picking() {
        use super::region::humanize_region;
        use super::*;
        use crate::model::Camera;

        let (_, k_boss) = humanize_region("ボス霧", &RegionShape::Point, None, 1).unwrap();
        let (_, k_hazard) = humanize_region("即死エリア", &RegionShape::Point, None, 2).unwrap();
        let (_, k_trans) = humanize_region("door_trigger", &RegionShape::Point, None, 3).unwrap();
        let (_, k_enemy) = humanize_region("patrol_01", &RegionShape::Point, None, 4).unwrap();
        let (_, k_env) = humanize_region("BGM_zone", &RegionShape::Point, None, 5).unwrap();
        assert_eq!(k_boss, RegionKind::Boss);
        assert_eq!(k_hazard, RegionKind::Hazard);
        assert_eq!(k_trans, RegionKind::Transition);
        assert_eq!(k_enemy, RegionKind::Enemy);
        assert_eq!(k_env, RegionKind::Environment);
        assert_ne!(k_boss.rgb_hex(), k_hazard.rgb_hex());
        assert_ne!(k_boss.rgb_hex(), k_trans.rgb_hex());
        assert_ne!(k_hazard.rgb_hex(), k_env.rgb_hex());

        let box_reg = MapRegion {
            name: "Boss fog gate #1".into(),
            raw_name: "ボス霧".into(),
            kind: RegionKind::Boss,
            msb_type: Some("Event"),
            entity_id: Some(10002500),
            position: Vec3::ZERO,
            rotation_deg: Vec3::ZERO,
            shape: RegionShape::Box {
                width: 4.0,
                depth: 4.0,
                height: 4.0,
            },
        };
        let scene = MapScene {
            map_id: "m10_00_00_00".into(),
            detail: MapDetail::Simplified,
            meshes: Vec::new(),
            instances: Vec::new(),
            enemies: Vec::new(),
            regions: vec![box_reg.clone()],
            bounds: (Vec3::splat(-5.0), Vec3::splat(5.0)),
            stats: MapLoadStats::default(),
        };
        let mut cam = Camera::fit((Vec3::splat(-5.0), Vec3::splat(5.0)));
        cam.target = Vec3::new(0.0, 2.0, 0.0);
        cam.distance = 20.0;
        let viewport = [800.0, 600.0];
        let vp = cam.view_proj(viewport[0] / viewport[1]);

        // Project the first box edge and aim 2 px off its midpoint: must hit region 0.
        let (a, b) = box_reg.wire_segments()[0];
        let (p0, p1, _) = project_segment(vp, viewport, a, b).expect("edge projects on screen");
        let mid = [(p0[0] + p1[0]) * 0.5 + 2.0, (p0[1] + p1[1]) * 0.5];
        assert_eq!(scene.pick_region_edge(vp, viewport, mid, 9.0), Some(0));
        // Far corner of the viewport should not hit.
        assert_eq!(scene.pick_region_edge(vp, viewport, [5.0, 5.0], 9.0), None);
    }

    #[test]
    fn a_plain_box_around_the_level_is_left_out() {
        use super::{MapDetail, MapInstance, MapLayers, MapLoadStats, MapMesh, MapScene};
        use veyveytool_viewport::glam::{Mat4, Vec3};
        let piece = |mesh, min: Vec3, max: Vec3| MapInstance {
            mesh,
            layer: MapLayers::MAP_PIECES,
            transform: Mat4::IDENTITY,
            world_aabb: (min, max),
            color: [1.0; 4],
            name: String::new(),
        };
        let mesh = |triangles| MapMesh {
            positions: Vec::new(),
            uvs: Vec::new(),
            triangles: vec![[0, 1, 2]; triangles],
            aabb: (Vec3::ZERO, Vec3::ONE),
            texture: None,
            layer: MapLayers::MAP_PIECES,
        };
        // Twenty rooms in a row, inside one piece as large as all of them.
        let kept = |outer: usize, rooms: usize| {
            let mut instances: Vec<_> = (0..rooms)
                .map(|i| Vec3::X * (i as f32 * 10.0))
                .map(|at| piece(0, at, at + Vec3::splat(10.0)))
                .collect();
            instances.push(piece(1, Vec3::splat(-5.0), Vec3::new(205.0, 15.0, 15.0)));
            let mut scene = MapScene {
                map_id: "m10_00_00_00".into(),
                detail: MapDetail::Simplified,
                meshes: vec![mesh(12), mesh(outer)],
                instances,
                enemies: Vec::new(),
                regions: Vec::new(),
                bounds: (Vec3::ZERO, Vec3::new(200.0, 10.0, 10.0)),
                stats: MapLoadStats::default(),
            };
            scene.drop_backdrops();
            scene.instances.len()
        };
        assert_eq!(kept(4, 20), 20);
        // A detailed piece is the level's own floor and walls.
        assert_eq!(kept(395, 20), 21);
        assert_eq!(kept(4, 2), 3);
    }

    #[test]
    fn titles_name_rank_and_file_enemies_and_maps() {
        let dsr = Title::DarkSoulsRemastered;
        assert_eq!(dsr.character_name(2500), Some("Hollow"));
        assert_eq!(dsr.character_name(2550), Some("Undead Soldier"));
        assert_eq!(dsr.character_name(9999), None);
        assert_eq!(Title::Sekiro.character_name(2500), None);
        assert_eq!(
            dsr.map_name("m10_01_00_00"),
            Some("Undead Burg / Undead Parish")
        );
    }
}
