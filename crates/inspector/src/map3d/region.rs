use super::msb_transform;
use crate::Title;
use veyveytool_viewport::glam::Vec3;

#[derive(Clone, Debug, PartialEq)]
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
pub(super) fn msb_region_type(title: Title, raw_type: u32) -> Option<(&'static str, RegionKind)> {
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

pub(super) fn humanize_region(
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
