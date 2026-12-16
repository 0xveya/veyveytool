//! Fast 3D map/environment scene loader (inspired by Smithbox's Map Editor and
//! SoulsFormats' MSB1/3/E layouts).
//!
//! Unpacks a map's `.msb`/`.msb.dcx` placements and regions, deduplicates
//! referenced models, reads all archives in one `(archive, offset)`-sorted
//! parallel batch via [`Source::read_batch`], and parses FLVERs either in
//! ultra-fast [`MapDetail::Simplified`] mode (`Flver::parse_geometry_only`) or
//! [`MapDetail::FullRes`] mode with parallel mip-capped DDS texture decoding.
use crate::{Catalog, Source, Title};
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::sync::Arc;
use std::time::Instant;
use veyveytool_arena::scratch_streaming;
use veyveytool_formats::{
    bnd, dcx,
    reader::{decode_utf16le, find_utf16_nul, shift_jis},
};
use veyveytool_textures::Texture;
use veyveytool_viewport::{
    Flver,
    glam::{Mat4, Vec3},
};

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

#[derive(Clone, Debug)]
pub enum RegionShape {
    Point,
    Sphere { radius: f32 },
    Cylinder { radius: f32, height: f32 },
    Box { width: f32, depth: f32, height: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionKind {
    Boss,
    Hazard,
    Transition,
    Spawn,
    Invasion,
    Enemy,
    Environment,
    Trigger,
    Other,
}

impl RegionKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Boss => "Boss",
            Self::Hazard => "Hazard",
            Self::Transition => "Transition",
            Self::Spawn => "Spawn",
            Self::Invasion => "Invasion",
            Self::Enemy => "Enemy",
            Self::Environment => "Environment",
            Self::Trigger => "Trigger",
            Self::Other => "Region",
        }
    }

    pub fn color(self) -> [f32; 4] {
        match self {
            Self::Boss => [0.97, 0.72, 0.24, 0.95],
            Self::Hazard => [0.97, 0.32, 0.29, 0.95],
            Self::Transition => [0.35, 0.65, 1.00, 0.92],
            Self::Spawn => [0.90, 0.82, 0.42, 0.92],
            Self::Invasion => [0.94, 0.36, 0.56, 0.92],
            Self::Enemy => [0.94, 0.53, 0.24, 0.92],
            Self::Environment => [0.64, 0.55, 0.94, 0.72],
            Self::Trigger => [0.28, 0.84, 0.94, 0.90],
            Self::Other => [0.38, 0.78, 0.72, 0.82],
        }
    }

    pub fn rgb_hex(self) -> u32 {
        let [r, g, b, _] = self.color();
        (((r * 255.0).round() as u32) << 16)
            | (((g * 255.0).round() as u32) << 8)
            | ((b * 255.0).round() as u32)
    }

    /// True for large ambient/audio/lighting boxes so gameplay triggers win edge hover ties.
    pub fn is_ambient(self) -> bool {
        matches!(self, Self::Environment)
    }
}

fn has_non_ascii(s: &str) -> bool {
    !s.is_ascii()
}

/// Decode the MSB `POINT_PARAM_ST` subtype ID for games that store one (DS3 / Elden Ring).
fn msb_region_type(title: Title, raw_type: u32) -> Option<(&'static str, RegionKind)> {
    match title {
        Title::DarkSouls3 => match raw_type {
            0 => Some(("Invasion point", RegionKind::Invasion)),
            1 => Some(("Env map point", RegionKind::Environment)),
            2 => Some(("Sound", RegionKind::Environment)),
            3 => Some(("SFX", RegionKind::Environment)),
            4 => Some(("Wind SFX", RegionKind::Environment)),
            5 => Some(("Spawn point", RegionKind::Spawn)),
            6 => Some(("Message", RegionKind::Other)),
            7 => Some(("Env map box", RegionKind::Environment)),
            8 => Some(("Wind area", RegionKind::Environment)),
            9 => Some(("Connection", RegionKind::Transition)),
            10 => Some(("Patrol route", RegionKind::Enemy)),
            11 => Some(("Buddy summon", RegionKind::Spawn)),
            12 => Some(("Muffling box", RegionKind::Environment)),
            13 => Some(("Muffling portal", RegionKind::Environment)),
            14 | 255 => Some(("Event", RegionKind::Trigger)),
            _ => None,
        },
        Title::EldenRing => match raw_type {
            0 => Some(("Invasion point", RegionKind::Invasion)),
            1 => Some(("Env map point", RegionKind::Environment)),
            2 => Some(("Sound", RegionKind::Environment)),
            3 => Some(("SFX", RegionKind::Environment)),
            4 => Some(("Wind SFX", RegionKind::Environment)),
            5 => Some(("Spawn point", RegionKind::Spawn)),
            6 => Some(("Message", RegionKind::Other)),
            7 => Some(("Env map box", RegionKind::Environment)),
            8 => Some(("Wind area", RegionKind::Environment)),
            9 => Some(("Connection", RegionKind::Transition)),
            10 | 16 => Some(("Patrol route", RegionKind::Enemy)),
            11 => Some(("Spirit summon", RegionKind::Spawn)),
            12 => Some(("Muffling box", RegionKind::Environment)),
            13 => Some(("Muffling portal", RegionKind::Environment)),
            14 => Some(("Sound region", RegionKind::Environment)),
            15 => Some(("Muffling plane", RegionKind::Environment)),
            17 => Some(("Map point", RegionKind::Trigger)),
            18 => Some(("Weather override", RegionKind::Environment)),
            19 => Some(("Auto draw group", RegionKind::Environment)),
            20 => Some(("Group defeat reward", RegionKind::Enemy)),
            21 => Some(("Map discovery", RegionKind::Trigger)),
            22 => Some(("Map participation", RegionKind::Trigger)),
            23 => Some(("Hitset", RegionKind::Environment)),
            24 => Some(("Fast travel restriction", RegionKind::Transition)),
            25 => Some(("Weather asset", RegionKind::Environment)),
            26 => Some(("Play area", RegionKind::Transition)),
            27 => Some(("Env map output", RegionKind::Environment)),
            28 => Some(("Spiritspring jump", RegionKind::Transition)),
            29 => Some(("Dummy", RegionKind::Other)),
            30 => Some(("Fall kill override", RegionKind::Hazard)),
            31 => Some(("Navmesh cut", RegionKind::Environment)),
            32 => Some(("Map name banner", RegionKind::Environment)),
            33 => Some(("Spiritspring landing", RegionKind::Transition)),
            34 => Some(("Torrent restriction", RegionKind::Transition)),
            255 => Some(("Event", RegionKind::Trigger)),
            _ => None,
        },
        _ => None,
    }
}

fn humanize_region(
    raw: &str,
    shape: &RegionShape,
    msb_hint: Option<(&'static str, RegionKind)>,
    idx: usize,
) -> Option<(String, RegionKind)> {
    let trimmed = raw.trim();
    // Skip unused FromSoftware developer placeholder regions.
    if trimmed.contains("未使用") || trimmed.to_ascii_lowercase().contains("unused") {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();

    // Classify + translate Japanese dev region tags into readable English labels.
    if trimmed.contains("侵入")
        || lower.contains("invad")
        || lower.contains("pvp")
        || lower.contains("multi")
    {
        let name = if has_non_ascii(trimmed) {
            format!("Invasion zone #{idx}")
        } else {
            trimmed.replace('_', " ")
        };
        return Some((name, RegionKind::Invasion));
    }
    if trimmed.contains("ボス") || lower.contains("boss") {
        let name = if trimmed.contains("召喚") || trimmed.contains("バディ") {
            format!("Boss summon zone #{idx}")
        } else if trimmed.contains("霧") || lower.contains("fog") {
            format!("Boss fog gate #{idx}")
        } else if has_non_ascii(trimmed) {
            format!("Boss trigger #{idx}")
        } else {
            trimmed.replace('_', " ")
        };
        return Some((name, RegionKind::Boss));
    }
    if trimmed.contains("即死")
        || trimmed.contains("落下")
        || lower.contains("kill")
        || lower.contains("death")
        || lower.contains("fall")
    {
        return Some((
            if has_non_ascii(trimmed) {
                format!("Kill / Fall hazard #{idx}")
            } else {
                trimmed.replace('_', " ")
            },
            RegionKind::Hazard,
        ));
    }
    if trimmed.contains("ワープ") || trimmed.contains("接続") || lower.contains("warp") {
        return Some((
            if has_non_ascii(trimmed) {
                format!("Area transition #{idx}")
            } else {
                trimmed.replace('_', " ")
            },
            RegionKind::Transition,
        ));
    }
    if trimmed.contains("扉")
        || trimmed.contains("門")
        || trimmed.contains("昇降")
        || lower.contains("door")
        || lower.contains("gate")
        || lower.contains("elevator")
        || lower.contains("ladder")
        || lower.contains("portal")
    {
        return Some((
            if has_non_ascii(trimmed) {
                format!("Gate / Door trigger #{idx}")
            } else {
                trimmed.replace('_', " ")
            },
            RegionKind::Transition,
        ));
    }
    if trimmed.contains("発見領域") || trimmed.contains("地図ポイント") {
        return Some((format!("Map discovery #{idx}"), RegionKind::Trigger));
    }
    if trimmed.contains("巡回")
        || trimmed.contains("敵")
        || lower.contains("patrol")
        || lower.contains("enemy")
        || lower.contains("aggro")
    {
        return Some((
            if has_non_ascii(trimmed) {
                format!("Enemy trigger #{idx}")
            } else {
                trimmed.replace('_', " ")
            },
            RegionKind::Enemy,
        ));
    }
    if trimmed.contains("召喚") || trimmed.contains("バディ") || lower.contains("summon") {
        return Some((
            if has_non_ascii(trimmed) {
                format!("Spirit summon zone #{idx}")
            } else {
                trimmed.replace('_', " ")
            },
            RegionKind::Spawn,
        ));
    }
    if trimmed.contains("祝福")
        || trimmed.contains("篝火")
        || trimmed.contains("開始")
        || lower.contains("bonfire")
        || lower.contains("grace")
        || lower.contains("spawn")
        || lower.contains("start")
        || lower.contains("player")
    {
        return Some((
            if has_non_ascii(trimmed) {
                format!("Spawn point #{idx}")
            } else {
                trimmed.replace('_', " ")
            },
            RegionKind::Spawn,
        ));
    }
    if trimmed.contains("血文字") || trimmed.contains("メッセージ") || lower.contains("message")
    {
        return Some((
            if has_non_ascii(trimmed) {
                format!("NPC message #{idx}")
            } else {
                trimmed.replace('_', " ")
            },
            RegionKind::Other,
        ));
    }
    if trimmed.contains("BGM")
        || trimmed.contains("サウンド")
        || lower.contains("bgm")
        || lower.contains("sound")
    {
        return Some((
            if has_non_ascii(trimmed) {
                format!("BGM / Sound zone #{idx}")
            } else {
                trimmed.replace('_', " ")
            },
            RegionKind::Environment,
        ));
    }
    if trimmed.contains("マップ名") {
        return Some((format!("Area banner #{idx}"), RegionKind::Environment));
    }
    if trimmed.contains("フォグ")
        || trimmed.contains("屋外")
        || trimmed.contains("環境")
        || trimmed.contains("GD_")
        || lower.contains("sfx")
        || lower.contains("env")
        || lower.contains("wind")
        || lower.contains("light")
        || lower.contains("cam")
        || lower.contains("hit")
        || lower.contains("muffl")
    {
        return Some((
            if has_non_ascii(trimmed) {
                format!("Atmosphere zone #{idx}")
            } else {
                trimmed.replace('_', " ")
            },
            RegionKind::Environment,
        ));
    }

    let kind = msb_hint.map(|(_, k)| k).unwrap_or_else(|| {
        if matches!(shape, RegionShape::Point) {
            RegionKind::Spawn
        } else {
            RegionKind::Trigger
        }
    });
    let name = if trimmed.is_empty() || has_non_ascii(trimmed) {
        if let Some((msb_label, _)) = msb_hint {
            format!("{msb_label} #{idx}")
        } else {
            format!("{} #{idx}", kind.label())
        }
    } else {
        trimmed.replace('_', " ")
    };
    Some((name, kind))
}

#[derive(Clone, Debug)]
pub struct MapRegion {
    pub name: String,
    pub raw_name: String,
    pub kind: RegionKind,
    pub msb_type: Option<&'static str>,
    pub entity_id: Option<u32>,
    pub position: Vec3,
    pub rotation_deg: Vec3,
    pub shape: RegionShape,
}

impl MapRegion {
    pub fn shape_label(&self) -> String {
        match self.shape {
            RegionShape::Point => "Point".to_string(),
            RegionShape::Sphere { radius } => format!("Sphere r={radius:.1} m"),
            RegionShape::Cylinder { radius, height } => {
                format!("Cylinder r={radius:.1} m, h={height:.1} m")
            }
            RegionShape::Box {
                width,
                depth,
                height,
            } => format!("Box {width:.1} × {depth:.1} × {height:.1} m"),
        }
    }

    /// Rough volume estimate used to break edge-pick ties in favor of tighter triggers.
    pub fn approx_volume(&self) -> f32 {
        match self.shape {
            RegionShape::Point => 1.0,
            RegionShape::Sphere { radius } => (4.0 / 3.0) * std::f32::consts::PI * radius.powi(3),
            RegionShape::Cylinder { radius, height } => {
                std::f32::consts::PI * radius * radius * height
            }
            RegionShape::Box {
                width,
                depth,
                height,
            } => width * depth * height,
        }
    }

    /// 3D wireframe edge segments in game space, shared between GPU rendering,
    /// hover edge picking, and highlight drawing.
    pub fn wire_segments(&self) -> Vec<(Vec3, Vec3)> {
        let mut out = Vec::new();
        match self.shape {
            RegionShape::Box {
                width,
                depth,
                height,
            } => {
                let tf = msb_transform(self.position, self.rotation_deg, Vec3::ONE);
                let hw = width * 0.5;
                let hd = depth * 0.5;
                let pts = [
                    Vec3::new(-hw, 0.0, -hd),
                    Vec3::new(hw, 0.0, -hd),
                    Vec3::new(hw, 0.0, hd),
                    Vec3::new(-hw, 0.0, hd),
                    Vec3::new(-hw, height, -hd),
                    Vec3::new(hw, height, -hd),
                    Vec3::new(hw, height, hd),
                    Vec3::new(-hw, height, hd),
                ]
                .map(|p| tf.transform_point3(p));
                const EDGES: [(usize, usize); 12] = [
                    (0, 1),
                    (1, 2),
                    (2, 3),
                    (3, 0),
                    (4, 5),
                    (5, 6),
                    (6, 7),
                    (7, 4),
                    (0, 4),
                    (1, 5),
                    (2, 6),
                    (3, 7),
                ];
                out.reserve(EDGES.len());
                for (a, b) in EDGES {
                    out.push((pts[a], pts[b]));
                }
            }
            RegionShape::Cylinder { radius, height } => {
                const SEG: usize = 16;
                let tf = msb_transform(self.position, self.rotation_deg, Vec3::ONE);
                out.reserve(SEG * 2 + 4);
                for i in 0..SEG {
                    let a0 = (i as f32 / SEG as f32) * std::f32::consts::TAU;
                    let a1 = ((i + 1) as f32 / SEG as f32) * std::f32::consts::TAU;
                    let (s0, c0) = a0.sin_cos();
                    let (s1, c1) = a1.sin_cos();
                    let b0 = tf.transform_point3(Vec3::new(c0 * radius, 0.0, s0 * radius));
                    let b1 = tf.transform_point3(Vec3::new(c1 * radius, 0.0, s1 * radius));
                    let t0 = tf.transform_point3(Vec3::new(c0 * radius, height, s0 * radius));
                    let t1 = tf.transform_point3(Vec3::new(c1 * radius, height, s1 * radius));
                    out.push((b0, b1));
                    out.push((t0, t1));
                    if i % 4 == 0 {
                        out.push((b0, t0));
                    }
                }
            }
            RegionShape::Sphere { radius } => {
                const SEG: usize = 16;
                let c = self.position;
                out.reserve(SEG * 3);
                for i in 0..SEG {
                    let a0 = (i as f32 / SEG as f32) * std::f32::consts::TAU;
                    let a1 = ((i + 1) as f32 / SEG as f32) * std::f32::consts::TAU;
                    let (s0, c0) = a0.sin_cos();
                    let (s1, c1) = a1.sin_cos();
                    out.push((
                        Vec3::new(c.x + c0 * radius, c.y, c.z + s0 * radius),
                        Vec3::new(c.x + c1 * radius, c.y, c.z + s1 * radius),
                    ));
                    out.push((
                        Vec3::new(c.x + c0 * radius, c.y + s0 * radius, c.z),
                        Vec3::new(c.x + c1 * radius, c.y + s1 * radius, c.z),
                    ));
                    out.push((
                        Vec3::new(c.x, c.y + s0 * radius, c.z + c0 * radius),
                        Vec3::new(c.x, c.y + s1 * radius, c.z + c1 * radius),
                    ));
                }
            }
            RegionShape::Point => {
                let c = self.position;
                let r = 0.75;
                out.reserve(3);
                out.push((c - Vec3::X * r, c + Vec3::X * r));
                out.push((c - Vec3::Y * r, c + Vec3::Y * r));
                out.push((c - Vec3::Z * r, c + Vec3::Z * r));
            }
        }
        out
    }

    /// Bounding sphere `(center, radius)` in game space for fast pick culling.
    pub fn bounding_sphere(&self) -> (Vec3, f32) {
        match self.shape {
            RegionShape::Point => (self.position, 0.8),
            RegionShape::Sphere { radius } => (self.position, radius),
            RegionShape::Cylinder { radius, height } => {
                let tf = msb_transform(self.position, self.rotation_deg, Vec3::ONE);
                let center = tf.transform_point3(Vec3::new(0.0, height * 0.5, 0.0));
                (center, (radius * radius + (height * 0.5).powi(2)).sqrt())
            }
            RegionShape::Box {
                width,
                depth,
                height,
            } => {
                let tf = msb_transform(self.position, self.rotation_deg, Vec3::ONE);
                let center = tf.transform_point3(Vec3::new(0.0, height * 0.5, 0.0));
                let r =
                    ((width * 0.5).powi(2) + (depth * 0.5).powi(2) + (height * 0.5).powi(2)).sqrt();
                (center, r)
            }
        }
    }
}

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
    /// backdrops) that would enclose the camera and hide the playable area.
    fn drop_backdrops(&mut self) {
        let (lo, hi) = self.framing_bounds();
        let limit = ((hi - lo).length() * 4.0).max(800.0);
        let before = self.instances.len();
        self.instances.retain(|i| {
            i.layer == MapLayers::ENEMIES || (i.world_aabb.1 - i.world_aabb.0).length() <= limit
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

#[derive(Clone, Debug)]
struct MsbPart {
    name: String,
    layer: u32,
    model_name: String,
    position: Vec3,
    rotation_deg: Vec3,
    scale: Vec3,
}

struct ParsedMsb {
    parts: Vec<MsbPart>,
    regions: Vec<MapRegion>,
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

#[inline(always)]
fn u32_at(data: &[u8], at: usize) -> Result<u32> {
    let end = at.checked_add(4).context("MSB offset overflow")?;
    let b = data.get(at..end).context("truncated MSB")?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

#[inline(always)]
fn f32_at(data: &[u8], at: usize) -> Result<f32> {
    Ok(f32::from_bits(u32_at(data, at)?))
}

#[inline(always)]
fn vec3_at(data: &[u8], at: usize) -> Result<Vec3> {
    Ok(Vec3::new(
        f32_at(data, at)?,
        f32_at(data, at + 4)?,
        f32_at(data, at + 8)?,
    ))
}

#[inline(always)]
fn offset(data: &[u8], at: usize, wide: bool) -> Result<usize> {
    let val = if wide {
        let end = at.checked_add(8).context("MSB offset overflow")?;
        let b = data.get(at..end).context("truncated MSB")?;
        u64::from_le_bytes(b.try_into()?)
    } else {
        u64::from(u32_at(data, at)?)
    };
    let val = usize::try_from(val)?;
    ensure!(val <= data.len(), "MSB offset outside file");
    Ok(val)
}

#[inline]
fn raw_text(data: &[u8], at: usize, wide: bool) -> Result<&[u8]> {
    let tail = data.get(at..).context("MSB string outside file")?;
    if wide {
        let len = find_utf16_nul(tail).context("unterminated MSB string")?;
        Ok(&tail[..len])
    } else {
        let end = memchr::memchr(0, tail).context("unterminated MSB string")?;
        Ok(&tail[..end])
    }
}

#[inline]
fn decode_msb_string(data: &[u8], at: usize, wide: bool) -> String {
    let Ok(raw) = raw_text(data, at, wide) else {
        return String::new();
    };
    if wide {
        decode_utf16le(raw)
    } else {
        shift_jis(raw)
    }
}

#[inline]
fn raw_eq_ascii(raw: &[u8], wide: bool, expected: &[u8]) -> bool {
    if wide {
        raw.len() == expected.len() * 2
            && raw
                .as_chunks::<2>()
                .0
                .iter()
                .zip(expected)
                .all(|(c, &e)| c[1] == 0 && c[0] == e)
    } else {
        raw == expected
    }
}

fn parse_msb(data: &[u8], title: Title) -> Result<ParsedMsb> {
    // DS2's MSB2 shares DS3's 64-bit offsets and UTF-16 names, with a
    // narrower part header: type byte at 0x08, model at 0x0C, position at 0x10.
    let ds2 = title == Title::DarkSouls2Scholar;
    let wide = ds2 || matches!(title, Title::DarkSouls3 | Title::EldenRing);
    ensure!(!wide || data.starts_with(b"MSB "), "invalid MSB header");
    let width = if wide { 8 } else { 4 };
    let er = title == Title::EldenRing;

    let part_type_off = if er {
        12
    } else if wide {
        8
    } else {
        4
    };
    let part_model_off = if er {
        20
    } else if ds2 {
        12
    } else if wide {
        16
    } else {
        12
    };
    let part_pos_off = if ds2 {
        0x10
    } else if wide {
        0x20
    } else {
        0x14
    };

    let mut table = if wide { 16 } else { 0 };
    let mut models: Vec<String> = Vec::new();
    let mut parts: Vec<MsbPart> = Vec::new();
    let mut regions: Vec<MapRegion> = Vec::new();

    for _ in 0..32 {
        let count = u32_at(data, table + if wide { 4 } else { 8 })? as usize;
        ensure!(count > 0, "empty MSB offset table");
        let name_at = offset(data, table + if wide { 8 } else { 4 }, wide)?;
        let name_raw = raw_text(data, name_at, wide)?;
        let entries = table + if wide { 16 } else { 12 };
        ensure!(
            count <= data.len().saturating_sub(entries) / width,
            "truncated MSB offset table"
        );

        if raw_eq_ascii(name_raw, wide, b"MODEL_PARAM_ST") {
            models.reserve(count - 1);
            for i in 0..count - 1 {
                let base = offset(data, entries + i * width, wide)?;
                let name_off = offset(data, base, wide)?;
                let name = decode_msb_string(data, base.saturating_add(name_off), wide);
                models.push(name);
            }
        } else if raw_eq_ascii(name_raw, wide, b"PARTS_PARAM_ST") {
            parts.reserve(count - 1);
            for i in 0..count - 1 {
                let base = offset(data, entries + i * width, wide)?;
                let kind = if ds2 {
                    u32::from(
                        *data
                            .get(base + part_type_off)
                            .context("truncated MSB part")?,
                    )
                } else {
                    u32_at(data, base + part_type_off)?
                };
                let layer = match kind {
                    0 => MapLayers::MAP_PIECES,
                    // Skip DummyObject/DummyAsset (9) — invisible cutscene/event placeholders.
                    1 | 13 => MapLayers::OBJECTS,
                    2 => MapLayers::ENEMIES,
                    5 | 11 => MapLayers::COLLISIONS,
                    _ => continue,
                };
                let model_idx = u32_at(data, base + part_model_off)? as usize;
                let Some(model_name) = models.get(model_idx) else {
                    continue;
                };
                if model_name.is_empty() {
                    continue;
                }
                let position = vec3_at(data, base + part_pos_off)?;
                let rotation_deg = vec3_at(data, base + part_pos_off + 12)?;
                let scale = vec3_at(data, base + part_pos_off + 24)?;
                let name_off = offset(data, base, wide)?;
                let name = decode_msb_string(data, base.saturating_add(name_off), wide);
                parts.push(MsbPart {
                    name,
                    layer,
                    model_name: model_name.clone(),
                    position,
                    rotation_deg,
                    scale,
                });
            }
        } else if raw_eq_ascii(name_raw, wide, b"POINT_PARAM_ST") {
            regions.reserve(count - 1);
            let shape_type_off = if wide { 16 } else { 12 };
            let pos_off = if ds2 {
                0x10
            } else if wide {
                20
            } else {
                16
            };
            let shape_data_off_field = if ds2 {
                0x30
            } else if wide {
                0x48
            } else {
                0x30
            };
            let entity_data_off_field = if ds2 {
                None
            } else if wide {
                Some(0x50)
            } else {
                Some(0x34)
            };
            for i in 0..count - 1 {
                let base = offset(data, entries + i * width, wide)?;
                let shape_type = if ds2 {
                    match data.get(base + 0x0A) {
                        Some(&b) => u32::from(b),
                        None => continue,
                    }
                } else {
                    let Ok(st) = u32_at(data, base + shape_type_off) else {
                        continue;
                    };
                    st
                };
                let Ok(position) = vec3_at(data, base + pos_off) else {
                    continue;
                };
                let Ok(rotation_deg) = vec3_at(data, base + pos_off + 12) else {
                    continue;
                };
                let shape_rel = offset(data, base + shape_data_off_field, wide).unwrap_or(0);
                let shape_at = base.saturating_add(shape_rel);
                let finite_pos = |v: f32, fallback: f32| {
                    if v.is_finite() && v > 0.0 && v < 10_000.0 {
                        v.max(0.25)
                    } else {
                        fallback
                    }
                };
                let shape = match shape_type {
                    1 | 2 if shape_rel > 0 && shape_at + 4 <= data.len() => RegionShape::Sphere {
                        radius: finite_pos(f32_at(data, shape_at).unwrap_or(1.0), 1.0),
                    },
                    3 if shape_rel > 0 && shape_at + 8 <= data.len() => RegionShape::Cylinder {
                        radius: finite_pos(f32_at(data, shape_at).unwrap_or(1.0), 1.0),
                        height: finite_pos(f32_at(data, shape_at + 4).unwrap_or(2.0), 2.0),
                    },
                    4 if shape_rel > 0 && shape_at + 8 <= data.len() => RegionShape::Box {
                        width: finite_pos(f32_at(data, shape_at).unwrap_or(2.0), 2.0),
                        depth: finite_pos(f32_at(data, shape_at + 4).unwrap_or(2.0), 2.0),
                        height: 0.5,
                    },
                    5 if shape_rel > 0 && shape_at + 12 <= data.len() => RegionShape::Box {
                        width: finite_pos(f32_at(data, shape_at).unwrap_or(2.0), 2.0),
                        depth: finite_pos(f32_at(data, shape_at + 4).unwrap_or(2.0), 2.0),
                        height: finite_pos(f32_at(data, shape_at + 8).unwrap_or(2.0), 2.0),
                    },
                    _ => RegionShape::Point,
                };
                let msb_hint = if !ds2 && wide {
                    u32_at(data, base + 8)
                        .ok()
                        .and_then(|raw_ty| msb_region_type(title, raw_ty))
                } else {
                    None
                };
                let entity_id = entity_data_off_field.and_then(|off_field| {
                    let rel = offset(data, base + off_field, wide).ok()?;
                    if rel == 0 {
                        return None;
                    }
                    let id = u32_at(data, base.saturating_add(rel)).ok()?;
                    (id > 0 && id < i32::MAX as u32).then_some(id)
                });
                let name_off = offset(data, base, wide).unwrap_or(0);
                let raw_name = decode_msb_string(data, base.saturating_add(name_off), wide);
                if let Some((name, kind)) =
                    humanize_region(&raw_name, &shape, msb_hint, regions.len() + 1)
                {
                    regions.push(MapRegion {
                        name,
                        raw_name,
                        kind,
                        msb_type: msb_hint.map(|(lbl, _)| lbl),
                        entity_id,
                        position,
                        rotation_deg,
                        shape,
                    });
                }
            }
        }

        let next = offset(data, entries + (count - 1) * width, wide)?;
        if next == 0 {
            return Ok(ParsedMsb { parts, regions });
        }
        table = next;
    }
    anyhow::bail!("MSB table cycle or too many tables")
}

/// Resolve candidate archive/file paths for a map piece, object/asset, or character model.
fn resolve_model_path(
    source: &dyn Source,
    title: Title,
    map_id: &str,
    layer: u32,
    model_name: &str,
) -> Option<String> {
    let lower = model_name.to_ascii_lowercase();
    let area = map_id.get(0..3)?; // e.g. "m10"
    let area_num = map_id.get(1..3)?; // e.g. "10"

    let candidates: Vec<String> = match (title, layer) {
        (Title::DarkSoulsRemastered | Title::DarkSoulsPtde, MapLayers::MAP_PIECES) => {
            let full = if lower.ends_with(&format!("a{area_num}")) {
                lower.clone()
            } else {
                format!("{lower}a{area_num}")
            };
            vec![
                format!("/map/{map_id}/{full}.flver.dcx"),
                format!("/map/{map_id}/{full}.flver"),
            ]
        }
        (Title::DarkSouls3, MapLayers::MAP_PIECES) => {
            let suffix = lower.strip_prefix('m').unwrap_or(&lower);
            vec![
                format!("/map/{map_id}/{map_id}_{suffix}.mapbnd.dcx"),
                format!("/map/{map_id}/{map_id}_{suffix}.mapbnd"),
            ]
        }
        (Title::EldenRing, MapLayers::MAP_PIECES) => {
            let suffix = lower.strip_prefix('m').unwrap_or(&lower);
            vec![
                format!("/map/{area}/{map_id}/{map_id}_{suffix}.mapbnd.dcx"),
                format!("/map/{map_id}/{map_id}_{suffix}.mapbnd.dcx"),
            ]
        }
        (Title::EldenRing, MapLayers::OBJECTS) => {
            // AEG099_001 -> /asset/aeg/aeg099/aeg099_001.geombnd.dcx
            if let Some((prefix, _)) = lower.split_once('_') {
                vec![
                    format!("/asset/aeg/{prefix}/{lower}.geombnd.dcx"),
                    format!("/asset/aeg/{prefix}/{lower}_l.geombnd.dcx"),
                ]
            } else {
                vec![format!("/obj/{lower}.objbnd.dcx")]
            }
        }
        (Title::DarkSouls2Scholar, MapLayers::OBJECTS) => vec![format!("/model/obj/{lower}.bnd")],
        (_, MapLayers::OBJECTS) => vec![
            format!("/obj/{lower}.objbnd.dcx"),
            format!("/obj/{lower}.objbnd"),
        ],
        (_, MapLayers::ENEMIES) => vec![
            format!("/chr/{lower}.chrbnd.dcx"),
            format!("/chr/{lower}.chrbnd"),
        ],
        _ => Vec::new(),
    };

    candidates.into_iter().find(|p| source.exists(p))
}

fn extract_flver_bytes(raw: &[u8]) -> Option<Vec<u8>> {
    if Flver::is(raw) {
        return Some(raw.to_vec());
    }
    scratch_streaming(|arena| {
        let dec = dcx::decompress_in(raw, arena).ok()?;
        if Flver::is(&dec) {
            return Some(dec.to_vec());
        }
        let mut found = None;
        let _ = bnd::with_entries(&dec, |entries| {
            for entry in entries {
                if found.is_some() {
                    break;
                }
                let name = entry.name();
                let lower = name.to_ascii_lowercase();
                if (lower.ends_with(".flver")
                    || lower.ends_with(".flver.dcx")
                    || lower.ends_with(".flv")
                    || lower.ends_with(".flv.dcx"))
                    && let Ok(inner) = dcx::decompress_in(entry.raw_data, arena)
                    && Flver::is(&inner)
                {
                    found = Some(inner.to_vec());
                }
            }
            Ok(())
        });
        found
    })
}

/// Build a simple unit-cube mesh (centered at origin, half-extent 0.5) used for
/// lightweight enemy markers or collision proxies when full model load is skipped.
fn unit_box_mesh(layer: u32) -> MapMesh {
    let positions = vec![
        [-0.5, 0.0, -0.5],
        [0.5, 0.0, -0.5],
        [0.5, 1.8, -0.5],
        [-0.5, 1.8, -0.5],
        [-0.5, 0.0, 0.5],
        [0.5, 0.0, 0.5],
        [0.5, 1.8, 0.5],
        [-0.5, 1.8, 0.5],
    ];
    let triangles = vec![
        [0, 1, 2],
        [0, 2, 3],
        [4, 6, 5],
        [4, 7, 6],
        [0, 4, 5],
        [0, 5, 1],
        [2, 6, 7],
        [2, 7, 3],
        [0, 3, 7],
        [0, 7, 4],
        [1, 5, 6],
        [1, 6, 2],
    ];
    MapMesh {
        aabb: (Vec3::new(-0.5, 0.0, -0.5), Vec3::new(0.5, 1.8, 0.5)),
        positions,
        uvs: Vec::new(),
        triangles,
        texture: None,
        layer,
    }
}

/// Extract the lowercase texture stem from a FLVER material texture path or `.tpf.dcx` entry name.
fn texture_stem(path: &str) -> String {
    let base = path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
        .to_ascii_lowercase();
    let base = base.strip_suffix(".dcx").unwrap_or(&base);
    base.rsplit_once('.')
        .map(|(b, _)| b)
        .unwrap_or(base)
        .to_owned()
}

/// Marks a DS2 map piece read from the map's split binder instead of a file.
const DS2_PIECE: &str = "#ds2-piece:";

/// The FLVER files of a DS2 map's pieces, keyed by lowercase model name
/// (`m0000`), read from `/model/map/<map>.mapbhd` + `.mapbdt`.
fn ds2_map_pieces(
    source: &dyn Source,
    map_id: &str,
    wanted: &rustc_hash::FxHashSet<String>,
) -> FxHashMap<String, Vec<u8>> {
    let mut out = FxHashMap::default();
    let paths = [
        format!("/model/map/{map_id}.mapbhd"),
        format!("/model/map/{map_id}.mapbdt"),
    ];
    let [Ok(bhd), Ok(bdt)]: [Result<Vec<u8>>; 2] = source
        .read_batch(&[paths[0].as_str(), paths[1].as_str()])
        .try_into()
        .unwrap_or_else(|_| [Err(anyhow::anyhow!("")), Err(anyhow::anyhow!(""))])
    else {
        return out;
    };
    let _ = bnd::with_split_entries(&bhd, &bdt, |entries| {
        for entry in entries {
            let name = entry.name();
            let file = name
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or(&name)
                .to_ascii_lowercase();
            if wanted.contains(&file)
                && let Some(model) = file.strip_suffix(".flv.dcx")
            {
                out.insert(model.to_owned(), entry.raw_data.to_vec());
            }
        }
        Ok(())
    });
    out
}

/// The texture pack of an Elden Ring asset texture (`aet210_012_a` ->
/// `/asset/aet/aet210/aet210_012.tpf.dcx`).
fn aet_texture_pack(stem: &str) -> Option<String> {
    let group = stem.get(0..6)?;
    let id = stem.get(7..10)?;
    (group.starts_with("aet")
        && group[3..].bytes().all(|b| b.is_ascii_digit())
        && stem.as_bytes().get(6) == Some(&b'_')
        && id.bytes().all(|b| b.is_ascii_digit()))
    .then(|| format!("/asset/aet/{group}/{group}_{id}.tpf.dcx"))
}

/// Load a map's texture packs in parallel (for [`MapDetail::FullRes`]) into a
/// lowercase stem -> `Arc<Texture>` dictionary, decoding at `max_texture` mip cap.
fn load_map_textures(
    source: &dyn Source,
    title: Title,
    map_id: &str,
    needed_stems: &rustc_hash::FxHashSet<String>,
    max_texture: u32,
) -> FxHashMap<String, Arc<Texture>> {
    let mut out = FxHashMap::default();
    if needed_stems.is_empty() {
        return out;
    }
    let Some(area) = map_id.get(0..3) else {
        return out;
    };
    let mut tpf_paths: Vec<String> = Vec::new();
    match title {
        Title::DarkSoulsRemastered
        | Title::DarkSoulsPtde
        | Title::DarkSouls3
        | Title::EldenRing => {
            for p in source.list(&format!("/map/{area}/")) {
                if p.ends_with(".tpf.dcx") || p.ends_with(".tpf") || p.ends_with(".tpfbhd") {
                    tpf_paths.push(p);
                }
            }
        }
        Title::DarkSouls2Scholar => {
            let pack = format!("/model/map/t{}.tpfbhd", &map_id[1..]);
            if source.exists(&pack) {
                tpf_paths.push(pack);
            }
        }
        _ => {}
    }

    // Elden Ring assets keep their textures per asset: `aet210_012_a` lives in
    // `/asset/aet/aet210/aet210_012.tpf.dcx`.
    if title == Title::EldenRing {
        let mut packs: Vec<String> = needed_stems
            .iter()
            .filter_map(|stem| aet_texture_pack(stem))
            .collect();
        packs.sort_unstable();
        packs.dedup();
        tpf_paths.extend(packs.into_iter().filter(|p| source.exists(p)));
    }

    // Read loose TPFs in one sorted batch.
    let direct_tpfs: Vec<&str> = tpf_paths
        .iter()
        .filter(|p| p.ends_with(".tpf") || p.ends_with(".tpf.dcx"))
        .map(String::as_str)
        .collect();
    let batch = source.read_batch(&direct_tpfs);

    let decoded_lists: Vec<Vec<(String, Arc<Texture>)>> = batch
        .into_par_iter()
        .filter_map(|res| res.ok())
        .map(|bytes| {
            let mut local = Vec::new();
            if let Ok(entries) = veyveytool_textures::tpf(&bytes) {
                for (name, dds) in entries {
                    let stem = texture_stem(&name);
                    if needed_stems.contains(&stem)
                        && let Ok(tex) = veyveytool_textures::decode_dds(&name, &dds, max_texture)
                    {
                        local.push((stem, Arc::new(tex)));
                    }
                }
            }
            local
        })
        .collect();
    for list in decoded_lists {
        for (stem, tex) in list {
            out.entry(stem).or_insert(tex);
        }
    }

    // Handle split `.tpfbhd` + `.tpfbdt` (Elden Ring & DS3).
    let bhd_paths: Vec<&str> = tpf_paths
        .iter()
        .filter(|p| p.ends_with(".tpfbhd"))
        .map(String::as_str)
        .collect();
    if !bhd_paths.is_empty() {
        let mut pair_paths: Vec<String> = Vec::with_capacity(bhd_paths.len() * 2);
        for &bhd in &bhd_paths {
            pair_paths.push(bhd.to_owned());
            pair_paths.push(format!("{}bdt", &bhd[..bhd.len() - 3]));
        }
        let refs: Vec<&str> = pair_paths.iter().map(String::as_str).collect();
        let raw_pairs = source.read_batch(&refs);
        let pair_decoded: Vec<Vec<(String, Arc<Texture>)>> = raw_pairs
            .as_chunks::<2>()
            .0
            .par_iter()
            .filter_map(|pair| {
                let bhd = pair[0].as_ref().ok()?;
                let bdt = pair[1].as_ref().ok()?;
                let mut local = Vec::new();
                let _ = bnd::with_split_entries(bhd, bdt, |entries| {
                    for entry in entries {
                        let ename = entry.name();
                        let stem = texture_stem(&ename);
                        if needed_stems.contains(&stem)
                            && let Ok(data) = entry.data_cow()
                            && let Ok(tpf_entries) = veyveytool_textures::tpf(&data)
                        {
                            for (tname, dds) in tpf_entries {
                                let tstem = texture_stem(&tname);
                                if needed_stems.contains(&tstem)
                                    && let Ok(tex) =
                                        veyveytool_textures::decode_dds(&tname, &dds, max_texture)
                                {
                                    local.push((tstem, Arc::new(tex)));
                                }
                            }
                        }
                    }
                    Ok(())
                });
                Some(local)
            })
            .collect();
        for list in pair_decoded {
            for (stem, tex) in list {
                out.entry(stem).or_insert(tex);
            }
        }
    }

    out
}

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
                let name = self.title.map_name(&id);
                by_id
                    .entry(id.clone())
                    .or_insert(MapInfo { id, name, path });
            }
        }
        by_id.into_values().collect()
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

        // 1. Read & parse MSB.
        let msb_t0 = Instant::now();
        let msb_raw = self.source().read(&map_info.path)?;
        let parsed = scratch_streaming(|arena| {
            let dec = dcx::decompress_in(&msb_raw, arena)?;
            parse_msb(&dec, self.title)
        })?;
        let msb_ms = msb_t0.elapsed().as_secs_f64() * 1000.0;

        // 2. Collect unique model archive paths for requested geometry layers.
        let mut unique_keys: Vec<(u32, String, String)> = Vec::new();
        let mut key_to_idx: FxHashMap<(u32, String), usize> = FxHashMap::default();

        for part in &parsed.parts {
            // Enemies always get lightweight proxy markers in Simplified mode so we don't
            // unpack 50 character binders just to see where enemies stand; in FullRes we
            // still use markers for enemies unless requested, keeping map loads snappy.
            if !load_layers.has(part.layer) {
                continue;
            }
            if part.layer == MapLayers::ENEMIES || part.layer == MapLayers::COLLISIONS {
                continue;
            }
            let key = (part.layer, part.model_name.to_ascii_lowercase());
            if key_to_idx.contains_key(&key) {
                continue;
            }
            if let Some(path) = resolve_model_path(
                self.source(),
                self.title,
                &map_info.id,
                part.layer,
                &part.model_name,
            ) {
                let idx = unique_keys.len();
                key_to_idx.insert(key, idx);
                unique_keys.push((part.layer, part.model_name.clone(), path));
            }
        }

        // DS2 keeps a map's pieces in one split binder: `m0000.flv.dcx` in
        // `/model/map/m10_04_00_00.mapbhd` + `.mapbdt`.
        let ds2_pieces =
            if self.title == Title::DarkSouls2Scholar && load_layers.has(MapLayers::MAP_PIECES) {
                let wanted: rustc_hash::FxHashSet<String> = parsed
                    .parts
                    .iter()
                    .filter(|p| p.layer == MapLayers::MAP_PIECES)
                    .map(|p| format!("{}.flv.dcx", p.model_name.to_ascii_lowercase()))
                    .collect();
                ds2_map_pieces(self.source(), &map_info.id, &wanted)
            } else {
                FxHashMap::default()
            };
        if !ds2_pieces.is_empty() {
            for part in &parsed.parts {
                if part.layer != MapLayers::MAP_PIECES {
                    continue;
                }
                let key = (part.layer, part.model_name.to_ascii_lowercase());
                if key_to_idx.contains_key(&key) || !ds2_pieces.contains_key(&key.1) {
                    continue;
                }
                key_to_idx.insert(key.clone(), unique_keys.len());
                unique_keys.push((
                    part.layer,
                    part.model_name.clone(),
                    format!("{DS2_PIECE}{}", key.1),
                ));
            }
        }

        // 3. Sorted parallel batch archive read!
        let io_t0 = Instant::now();
        let batch_paths: Vec<&str> = unique_keys
            .iter()
            .map(|(_, _, p)| p.as_str())
            .filter(|p| !p.starts_with(DS2_PIECE))
            .collect();
        let mut read = self.source().read_batch(&batch_paths).into_iter();
        let mut ds2_pieces = ds2_pieces;
        let raw_files: Vec<Result<Vec<u8>>> = unique_keys
            .iter()
            .map(|(_, _, p)| match p.strip_prefix(DS2_PIECE) {
                Some(model) => ds2_pieces
                    .remove(model)
                    .with_context(|| format!("{model} missing from the map binder")),
                None => read
                    .next()
                    .unwrap_or_else(|| Err(anyhow::anyhow!("missing read"))),
            })
            .collect();
        let io_ms = io_t0.elapsed().as_secs_f64() * 1000.0;

        // 4. Parallel FLVER parsing across all unique map models!
        let parse_t0 = Instant::now();
        enum ParsedModel {
            Simplified(Vec<MapMesh>),
            Full(Vec<(MapMesh, Option<String>)>),
        }

        let matbins = match detail {
            MapDetail::FullRes { .. } if self.title == Title::EldenRing => Some(self.matbins()),
            _ => None,
        };

        let parsed_models: Vec<Option<ParsedModel>> = raw_files
            .into_par_iter()
            .zip(unique_keys.par_iter())
            .map(|(res, (layer, _, _))| {
                let raw = res.ok()?;
                let flver_bytes = extract_flver_bytes(&raw)?;
                match detail {
                    MapDetail::Simplified => {
                        let static_flver = Flver::parse_geometry_only(&flver_bytes, true).ok()?;
                        let meshes = static_flver
                            .meshes
                            .into_iter()
                            .filter(|m| !m.triangles.is_empty())
                            .filter_map(|m| {
                                let aabb = aabb_of_positions(&m.positions);
                                // Drop skybox/cloud/fog cards or exotic compressed assets from Objects layer.
                                if *layer == MapLayers::OBJECTS
                                    && (aabb.1 - aabb.0).length() > 160.0
                                {
                                    return None;
                                }
                                Some(MapMesh {
                                    positions: m.positions,
                                    uvs: Vec::new(),
                                    triangles: m.triangles,
                                    aabb,
                                    texture: None,
                                    layer: *layer,
                                })
                            })
                            .collect();
                        Some(ParsedModel::Simplified(meshes))
                    }
                    MapDetail::FullRes { .. } => {
                        let flver = Flver::parse(&flver_bytes).ok()?;
                        let mut out = Vec::with_capacity(flver.meshes.len());
                        for m in flver.meshes {
                            if m.triangles.is_empty() {
                                continue;
                            }
                            // DS2 embeds invisible shadow-caster proxy meshes (`Shadow.mtd`,
                            // `Shadow_Alp_1bit.mtd`) and additive light-shaft cards (`_Add.mtd`)
                            // that aren't opaque scene geometry.
                            let mtd_stem = texture_stem(&m.mtd);
                            if mtd_stem == "shadow"
                                || mtd_stem.starts_with("shadow_")
                                || mtd_stem.ends_with("_add")
                            {
                                continue;
                            }
                            let mut positions = Vec::with_capacity(m.vertices.len());
                            let mut uvs = Vec::with_capacity(m.vertices.len());
                            let mut valid = true;
                            for v in &m.vertices {
                                let p = v.position;
                                if !(p.is_finite() && p.abs().max_element() < 10_000.0) {
                                    valid = false;
                                    break;
                                }
                                positions.push(p.to_array());
                                uvs.push(v.uv);
                            }
                            if !valid {
                                continue;
                            }
                            let aabb = aabb_of_positions(&positions);
                            if *layer == MapLayers::OBJECTS && (aabb.1 - aabb.0).length() > 160.0 {
                                continue;
                            }
                            // Pick diffuse/albedo texture stem (direct FLVER texture or ER MATBIN).
                            let diffuse = m
                                .textures
                                .iter()
                                .find(|(kind, path)| {
                                    !path.is_empty()
                                        && (kind.contains("Diffuse") || kind.contains("Albedo"))
                                })
                                .or_else(|| m.textures.iter().find(|(_, path)| !path.is_empty()))
                                .map(|(_, path)| texture_stem(path))
                                .or_else(|| {
                                    let mb = matbins?;
                                    let key = texture_stem(&m.mtd);
                                    mb.get(&key).cloned()
                                });
                            out.push((
                                MapMesh {
                                    positions,
                                    uvs,
                                    triangles: m.triangles,
                                    aabb,
                                    texture: None,
                                    layer: *layer,
                                },
                                diffuse,
                            ));
                        }
                        Some(ParsedModel::Full(out))
                    }
                }
            })
            .collect();
        let parse_ms = parse_t0.elapsed().as_secs_f64() * 1000.0;

        // 5. Optional parallel mip-capped DDS texture decoding for FullRes mode.
        let tex_t0 = Instant::now();
        let mut meshes: Vec<MapMesh> = Vec::new();
        let mut model_mesh_ranges: Vec<(usize, usize)> = Vec::with_capacity(parsed_models.len());

        match detail {
            MapDetail::Simplified => {
                for pm in parsed_models {
                    let start = meshes.len();
                    if let Some(ParsedModel::Simplified(list)) = pm {
                        meshes.extend(list);
                    }
                    model_mesh_ranges.push((start, meshes.len()));
                }
            }
            MapDetail::FullRes { max_texture } => {
                let mut needed = rustc_hash::FxHashSet::default();
                let mut mesh_stems: Vec<Option<String>> = Vec::new();
                for pm in parsed_models {
                    let start = meshes.len();
                    if let Some(ParsedModel::Full(list)) = pm {
                        for (mesh, stem) in list {
                            if let Some(ref s) = stem {
                                needed.insert(s.clone());
                            }
                            meshes.push(mesh);
                            mesh_stems.push(stem);
                        }
                    }
                    model_mesh_ranges.push((start, meshes.len()));
                }
                let textures = load_map_textures(
                    self.source(),
                    self.title,
                    &map_info.id,
                    &needed,
                    max_texture,
                );
                for (mesh, stem) in meshes.iter_mut().zip(mesh_stems) {
                    if let Some(s) = stem
                        && let Some(tex) = textures.get(&s)
                    {
                        mesh.texture = Some(tex.clone());
                    }
                }
            }
        }
        let texture_ms = tex_t0.elapsed().as_secs_f64() * 1000.0;

        // Shared lightweight proxy mesh for Enemies layer markers.
        let enemy_marker_mesh = meshes.len();
        meshes.push(unit_box_mesh(MapLayers::ENEMIES));

        // Build chr model -> (display_name, is_boss) index for friendly enemy pins.
        let mut chr_names: FxHashMap<String, (String, bool)> = FxHashMap::default();
        for e in &self.enemies {
            let model = e.model().to_ascii_lowercase();
            let name = e.name();
            if name == e.model() {
                continue;
            }
            chr_names
                .entry(model)
                .and_modify(|(existing, boss)| {
                    if e.boss && !*boss {
                        *existing = name.clone();
                        *boss = true;
                    }
                })
                .or_insert((name, e.boss));
        }

        // 6. Build placed instances, enemy placements & overall world bounds.
        let mut instances = Vec::with_capacity(parsed.parts.len());
        let mut enemies: Vec<MapEnemy> = Vec::new();
        let mut world_min = Vec3::splat(f32::INFINITY);
        let mut world_max = Vec3::splat(f32::NEG_INFINITY);
        let mut total_triangles = 0usize;

        for part in parsed.parts {
            if part.layer == MapLayers::ENEMIES {
                let model_lower = part.model_name.to_ascii_lowercase();
                // Skip invisible player-rig / dummy utility characters (c0000, c1000).
                if model_lower == "c0000" || model_lower == "c1000" {
                    continue;
                }
                let (display_name, is_boss) = chr_names
                    .get(&model_lower)
                    .cloned()
                    .or_else(|| {
                        let chr = model_lower.strip_prefix('c')?.parse().ok()?;
                        Some((self.title.character_name(chr)?, false))
                    })
                    .unwrap_or_else(|| (part.model_name.clone(), false));
                let transform = msb_transform(part.position, part.rotation_deg, Vec3::ONE);
                let world_aabb = transform_aabb(meshes[enemy_marker_mesh].aabb, transform);
                instances.push(MapInstance {
                    mesh: enemy_marker_mesh,
                    layer: MapLayers::ENEMIES,
                    transform,
                    world_aabb,
                    color: if is_boss {
                        [0.96, 0.72, 0.24, 1.0]
                    } else {
                        layer_color(MapLayers::ENEMIES)
                    },
                    name: part.name.clone(),
                });
                enemies.push(MapEnemy {
                    name: part.name,
                    model_name: part.model_name,
                    display_name,
                    is_boss,
                    position: part.position,
                    rotation_deg: part.rotation_deg,
                });
                continue;
            }
            let key = (part.layer, part.model_name.to_ascii_lowercase());
            let Some(&model_idx) = key_to_idx.get(&key) else {
                continue;
            };
            let (start, end) = model_mesh_ranges[model_idx];
            let transform = msb_transform(part.position, part.rotation_deg, part.scale);
            let color = layer_color(part.layer);
            for (mesh_idx, mesh) in meshes.iter().enumerate().take(end).skip(start) {
                let world_aabb = transform_aabb(mesh.aabb, transform);
                if part.layer == MapLayers::MAP_PIECES {
                    world_min = world_min.min(world_aabb.0);
                    world_max = world_max.max(world_aabb.1);
                }
                total_triangles += mesh.triangles.len();
                instances.push(MapInstance {
                    mesh: mesh_idx,
                    layer: part.layer,
                    transform,
                    world_aabb,
                    color,
                    name: part.name.clone(),
                });
            }
        }

        if !world_min.x.is_finite() {
            for inst in &instances {
                world_min = world_min.min(inst.world_aabb.0);
                world_max = world_max.max(inst.world_aabb.1);
            }
        }
        if !world_min.x.is_finite() {
            world_min = Vec3::splat(-10.0);
            world_max = Vec3::splat(10.0);
        }

        let stats = MapLoadStats {
            msb_ms,
            io_ms,
            parse_ms,
            texture_ms,
            total_ms: total_t0.elapsed().as_secs_f64() * 1000.0,
            unique_models: unique_keys.len(),
            instances: instances.len(),
            triangles: total_triangles,
            enemies: enemies.len(),
            regions: parsed.regions.len(),
        };

        let mut scene = MapScene {
            map_id: map_info.id,
            detail,
            meshes,
            instances,
            enemies,
            regions: parsed.regions,
            bounds: (world_min, world_max),
            stats,
        };
        scene.drop_backdrops();
        Ok(scene)
    }
}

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
            super::aet_texture_pack("aet210_012_a").as_deref(),
            Some("/asset/aet/aet210/aet210_012.tpf.dcx")
        );
        assert_eq!(super::aet_texture_pack("systex_dummy"), None);
        assert_eq!(super::aet_texture_pack("aat500_furblurnoise_01_a"), None);
    }

    #[test]
    fn region_kinds_and_edge_picking() {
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
    fn titles_name_rank_and_file_enemies_and_maps() {
        let dsr = Title::DarkSoulsRemastered;
        assert_eq!(dsr.character_name(2500).as_deref(), Some("Hollow"));
        assert_eq!(dsr.character_name(2550).as_deref(), Some("Undead Soldier"));
        assert_eq!(dsr.character_name(9999), None);
        assert_eq!(Title::Sekiro.character_name(2500), None);
        assert_eq!(
            dsr.map_name("m10_01_00_00").as_deref(),
            Some("Undead Burg / Undead Parish")
        );
    }
}
