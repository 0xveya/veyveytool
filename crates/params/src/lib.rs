//! PARAM tables from a game's parameter binder, and the three fields an
//! attack hitbox needs: NPC behavior variation (NpcParam), the behavior that
//! an animation event invokes (BehaviorParam) and the attack's hit spheres
//! and capsules (AtkParam_Npc).
//!
//! - Dark Souls Remastered: `/param/GameParam/GameParam.parambnd.dcx`.
//! - Dark Souls III: `Data0.bdt`, and Elden Ring: `regulation.bin`, both
//!   AES-256-CBC encrypted regulations ([`decrypt_regulation`]).
//!
//! PARAM layout, regulation keys and field offsets follow SoulsFormats and
//! DSAnimStudio (GPL-3.0).
use aes::Aes256;
use aes::cipher::{BlockDecrypt, KeyInit, generic_array::GenericArray};
use anyhow::{Context, Result, bail, ensure};
use std::collections::HashMap;
use veyveytool_formats::{bnd, dcx};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Dark Souls / Remastered: 4 hits per attack.
    Ds1,
    /// Dark Souls III: 16 hits.
    Ds3,
    /// Elden Ring: 16 hits, NpcParam rows start with 4 padding bytes.
    Er,
}

pub struct Param {
    rows: HashMap<i32, usize>,
    ids: Vec<i32>,
    size: usize,
    data: Vec<u8>,
    names: HashMap<i32, String>,
}

impl Param {
    pub fn parse(data: Vec<u8>) -> Result<Self> {
        ensure!(data.len() > 0x40, "PARAM too short");
        ensure!(data[0x2C] == 0, "big-endian PARAMs are not supported");
        let f2d = data[0x2D];
        let long = f2d & 0x04 != 0;
        let int_data = f2d & 0x01 != 0 && f2d & 0x02 != 0;
        let count = u16::from_le_bytes([data[0x0A], data[0x0B]]) as usize;
        let mut at = if long || int_data { 0x40 } else { 0x30 };
        let width = if long { 24 } else { 12 };
        ensure!(
            count <= data.len().saturating_sub(at) / width,
            "truncated PARAM row table"
        );
        let table_end = at + count * width;
        let mut rows = HashMap::with_capacity(count);
        let mut ids = Vec::with_capacity(count);
        let mut offsets = Vec::with_capacity(count);
        let mut name_offsets = Vec::new();
        let mut names = HashMap::new();
        for _ in 0..count {
            let id = i32::from_le_bytes(data[at..at + 4].try_into()?);
            let name_at = if long {
                u64::from_le_bytes(data[at + 16..at + 24].try_into()?) as usize
            } else {
                u32::from_le_bytes(data[at + 8..at + 12].try_into()?) as usize
            };
            if name_at > 0 {
                name_offsets.push(name_at);
            }
            if name_at > 0
                && let Some(bytes) = data.get(name_at..)
            {
                let name = if data[0x2E] != 0 {
                    let words: Vec<u16> = bytes
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|w| u16::from_le_bytes([w[0], w[1]]))
                        .take_while(|w| *w != 0)
                        .collect();
                    String::from_utf16_lossy(&words)
                } else {
                    String::from_utf8_lossy(
                        &bytes[..bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len())],
                    )
                    .into_owned()
                };
                if !name.trim().is_empty() {
                    names.insert(id, name);
                }
            }
            let offset = if long {
                let o = u64::from_le_bytes(data[at + 8..at + 16].try_into()?) as usize;
                at += 24;
                o
            } else {
                let o = u32::from_le_bytes(data[at + 4..at + 8].try_into()?) as usize;
                at += 12;
                o
            };
            rows.insert(id, offset);
            ids.push(id);
            offsets.push(offset);
        }
        // Row data sits between the row table and the names that follow it.
        let size = match offsets.as_slice() {
            [a, b, ..] => b.saturating_sub(*a),
            [a] => {
                // Trailing strings: row names, the header's strings offset and, with
                // OffsetParamType, the param type string.
                let strings = u32::from_le_bytes(data[0..4].try_into()?) as usize;
                let type_offset = (f2d & 0x80 != 0)
                    .then(|| u64::from_le_bytes(data[0x10..0x18].try_into().unwrap_or_default()))
                    .and_then(|o| usize::try_from(o).ok());
                name_offsets
                    .iter()
                    .copied()
                    .chain([strings])
                    .chain(type_offset)
                    .filter(|n| n > a && *n <= data.len())
                    .min()
                    .unwrap_or(data.len())
                    .saturating_sub(*a)
            }
            [] => 0,
        };
        if let Some(bad) = offsets.iter().find(|o| **o < table_end) {
            bail!("PARAM row at {bad:#x} overlaps the row table (ends {table_end:#x})");
        }
        ensure!(
            offsets.is_empty() || size > 0,
            "PARAM row stride is zero (rows at {:#x} and {:#x})",
            offsets[0],
            offsets.get(1).copied().unwrap_or(offsets[0])
        );
        if let Some(bad) = offsets
            .iter()
            .find(|o| o.checked_add(size).is_none_or(|end| end > data.len()))
        {
            bail!(
                "PARAM row at {bad:#x} (stride {size:#x}) is past the end ({:#x})",
                data.len()
            );
        }
        Ok(Self {
            rows,
            ids,
            size,
            data,
            names,
        })
    }

    pub fn ids(&self) -> &[i32] {
        &self.ids
    }

    pub fn row(&self, id: i32) -> Option<&[u8]> {
        let at = *self.rows.get(&id)?;
        self.data.get(at..at.checked_add(self.size)?)
    }
}

fn f32_at(row: &[u8], at: usize) -> Option<f32> {
    Some(f32::from_le_bytes(row.get(at..at + 4)?.try_into().ok()?))
}
fn i32_at(row: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(row.get(at..at + 4)?.try_into().ok()?))
}
fn i16_at(row: &[u8], at: usize) -> Option<i16> {
    Some(i16::from_le_bytes(row.get(at..at + 2)?.try_into().ok()?))
}

const DS3_KEY: &[u8; 32] = b"ds3#jn/8_7(rsY9pg55GFN7VFL#+3n/)";
const ER_KEY: [u8; 32] = [
    0x99, 0xBF, 0xFC, 0x36, 0x6A, 0x6B, 0xC8, 0xC6, 0xF5, 0x82, 0x7D, 0x09, 0x36, 0x02, 0xD6, 0x76,
    0xC4, 0x28, 0x92, 0xA0, 0x1C, 0x20, 0x7F, 0xB0, 0x24, 0xD3, 0xAF, 0x4E, 0x49, 0x3F, 0xEF, 0x99,
];

/// Decrypt a regulation (IV in the first 16 bytes, AES-256-CBC, no padding)
/// and undo its DCX compression.
pub fn decrypt_regulation(data: &[u8], layout: Layout) -> Result<Vec<u8>> {
    let key = match layout {
        Layout::Ds3 => DS3_KEY,
        Layout::Er => &ER_KEY,
        Layout::Ds1 => bail!("Dark Souls has no encrypted regulation"),
    };
    ensure!(
        data.len() > 32 && data.len().is_multiple_of(16),
        "regulation size is not a multiple of 16"
    );
    let cipher = Aes256::new(GenericArray::from_slice(key));
    let mut prev: [u8; 16] = data[..16].try_into()?;
    let mut out = Vec::with_capacity(data.len() - 16);
    for chunk in data[16..].as_chunks::<16>().0 {
        let mut block = GenericArray::clone_from_slice(chunk);
        cipher.decrypt_block(&mut block);
        for (b, p) in block.iter_mut().zip(prev) {
            *b ^= p;
        }
        out.extend_from_slice(&block);
        prev = *chunk;
    }
    if out.starts_with(b"DCX") {
        out = dcx::decompress(&out)?;
    }
    Ok(out)
}

/// How a child bullet comes from its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BulletChild {
    /// Spawned where the parent hits or expires (explosions).
    OnHit,
    /// Spawned repeatedly along the parent's flight.
    Along,
}

/// One bullet of a [`GameParams::bullet_tree`].
#[derive(Clone, Debug)]
pub struct BulletNode {
    pub bullet: i32,
    /// How it was reached; `None` for the bullet the animation fires.
    pub via: Option<BulletChild>,
    /// Index of the bullet that created it in the same tree.
    pub parent: Option<usize>,
    pub atk: Option<i32>,
    pub hits: Vec<Hit>,
    /// The bullet's own hit radius and the radius it grows to (Elden Ring:
    /// BulletParam `hitRadius` / `hitRadiusMax`; 0 when unknown).
    pub radius: f32,
    pub radius_max: f32,
    pub flight: Flight,
    /// What its attack mostly deals; `None` for bullets that deal nothing.
    pub element: Option<Element>,
}

/// The damage type an attack mostly deals (any magic, fire, lightning or
/// holy counts over physical: that is what the effect looks like).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Element {
    Physical,
    Magic,
    Fire,
    Lightning,
    Holy,
}

/// How a bullet moves and lasts (Elden Ring BulletParam; defaults elsewhere).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    /// Seconds it exists (`life`); 0 when unknown.
    pub life: f32,
    /// Meters before it ends (`dist`); 0 = no limit.
    pub dist: f32,
    /// `initVellocity` and `maxVellocity` (m/s), reached over `accel_time` s.
    pub speed: f32,
    pub speed_max: f32,
    pub accel_time: f32,
    /// Seconds to grow from `radius` to `radius_max` (`spreadTime`).
    pub spread_time: f32,
    /// Bullets fired at once (`numShoot`), fanned `angle + i * angle_step`
    /// degrees around the vertical.
    pub count: u16,
    pub angle: f32,
    pub angle_step: f32,
    /// Degrees up from level it is fired at (`shootAngleXZ`, negative is
    /// down); 0 keeps the dummy poly's own direction.
    pub pitch: f32,
    /// Seconds between bullets created along the flight (mean of
    /// `intervalCreateTimeMin/Max`); 0 = none.
    pub interval: f32,
    /// The effect it shows while it exists (`sfxId_Bullet`); 0 = none.
    pub sfx: i32,
}

impl Default for Flight {
    fn default() -> Self {
        Self {
            life: 0.0,
            dist: 0.0,
            speed: 0.0,
            speed_max: 0.0,
            accel_time: 0.0,
            spread_time: 0.0,
            count: 1,
            angle: 0.0,
            angle_step: 0.0,
            pitch: 0.0,
            interval: 0.0,
            sfx: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub radius: f32,
    /// Dummy poly reference ids (`% 1000`); `dmy2 < 0` means a sphere,
    /// otherwise a capsule between the two.
    pub dmy1: i16,
    pub dmy2: i16,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Behavior {
    Attack { atk: i32, hits: Vec<Hit> },
    Bullet(i32),
    Other(u8, i32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NpcBinding {
    pub row: i32,
    pub variation: i32,
    pub think: Option<i32>,
    pub name: Option<String>,
}

pub struct GameParams {
    pub layout: Layout,
    atk: Param,
    behavior: Param,
    npc: Option<Param>,
    bullet: Option<Param>,
    think: Option<Param>,
}

impl GameParams {
    /// From the parameter binder (`.parambnd` or a decrypted regulation).
    pub fn from_binder(data: &[u8], layout: Layout) -> Result<Self> {
        let data = if data.starts_with(b"DCX") {
            dcx::decompress(data)?
        } else {
            data.to_vec()
        };
        let files = bnd::read(&data)?;
        // A missing table is None; a present table that fails to parse is an error.
        let find = |name: &str| -> Result<Option<Param>> {
            let Some(f) = files.iter().find(|f| {
                let n = f.file_name().to_lowercase();
                n == name || n.trim_end_matches(".param") == name.trim_end_matches(".param")
            }) else {
                return Ok(None);
            };
            Param::parse(f.data.clone())
                .map(Some)
                .with_context(|| format!("read {}", f.file_name()))
        };
        Ok(Self {
            layout,
            atk: find("atkparam_npc.param")?.context("no AtkParam_Npc in the parameters")?,
            behavior: find("behaviorparam.param")?.context("no BehaviorParam in the parameters")?,
            npc: find("npcparam.param")?,
            // Elden Ring names it Bullet.param; the older games BulletParam.param.
            bullet: match find("bulletparam.param")? {
                Some(bullet) => Some(bullet),
                None => find("bullet.param")?,
            },
            think: find("npcthinkparam.param")?,
        })
    }

    /// NPC rows, including their explicit combat binding. A model may have many.
    pub fn npcs(&self) -> impl Iterator<Item = NpcBinding> + '_ {
        self.npc
            .iter()
            .flat_map(|npc| npc.ids().iter().filter_map(|id| self.npc(*id)))
    }

    pub fn npc(&self, id: i32) -> Option<NpcBinding> {
        let npc = self.npc.as_ref()?;
        let row = npc.row(id)?;
        let start = if self.layout == Layout::Er { 4 } else { 0 };
        Some(NpcBinding {
            row: id,
            variation: i32_at(row, start)?,
            // Later games repurposed this field; MSB supplies the think id.
            think: (self.layout == Layout::Ds1)
                .then(|| i32_at(row, 4))
                .flatten()
                .filter(|id| *id >= 0),
            name: npc.names.get(&id).cloned(),
        })
    }

    pub fn battle_id(&self, think: i32) -> Option<u32> {
        let start = if self.layout == Layout::Er { 4 } else { 0 };
        let row = self.think.as_ref()?.row(think)?;
        u32::try_from(i32_at(row, start + 4)?)
            .ok()
            .filter(|id| *id > 0)
    }

    pub fn npc_variation(&self, row: i32) -> Option<i32> {
        self.npc(row).map(|npc| npc.variation)
    }

    /// The behavior variation of a model's first NpcParam row (falls back
    /// to the model id, which most enemies use).
    pub fn behavior_variation(&self, chr: u32) -> i32 {
        let Some(npc) = &self.npc else {
            return chr as i32;
        };
        let (div, at) = match self.layout {
            Layout::Er => (10_000, 4),
            _ => (100, 0),
        };
        let mut ids: Vec<i32> = npc
            .ids()
            .iter()
            .copied()
            .filter(|id| *id as u32 / div == chr)
            .collect();
        ids.sort_unstable();
        ids.first()
            .and_then(|id| npc.row(*id))
            .and_then(|row| i32_at(row, at))
            .filter(|v| *v > 0)
            .unwrap_or(chr as i32)
    }

    /// Model mask groups shown by default (NpcParam modelDispMask bits of
    /// the model's first row): 16 in DS1, 32 in DS3/ER.
    pub fn draw_mask(&self, chr: u32) -> Option<Vec<u8>> {
        let npc = self.npc.as_ref()?;
        let (div, start) = match self.layout {
            Layout::Er => (10_000, 4),
            _ => (100, 0),
        };
        let mut ids: Vec<i32> = npc
            .ids()
            .iter()
            .copied()
            .filter(|id| *id as u32 / div == chr)
            .collect();
        ids.sort_unstable();
        let row = npc.row(*ids.first()?)?;
        // Two mask bytes in Dark Souls, four later.
        let mut bytes = [0u8; 4];
        let mut len = 2;
        bytes[0] = *row.get(start + 0x146)?;
        bytes[1] = *row.get(start + 0x147)?;
        if self.layout != Layout::Ds1 {
            bytes[2] = *row.get(start + 0x14A)?;
            bytes[3] = *row.get(start + 0x14B)?;
            len = 4;
        }
        Some(
            (0..len * 8)
                .filter(|i| bytes[i / 8] & (1 << (i % 8)) != 0)
                .map(|i| i as u8)
                .collect(),
        )
    }

    /// What an animation's attack/bullet event invokes:
    /// BehaviorParam `200000000 + variation * 1000 + judge` for NPCs.
    pub fn behavior(&self, variation: i32, judge: i32) -> Option<Behavior> {
        let id = 200_000_000 + variation * 1000 + judge;
        let row = self
            .behavior
            .row(id)
            // Variants often reuse the base variation's behaviors.
            .or_else(|| {
                self.behavior
                    .row(200_000_000 + (variation / 100 * 100) * 1000 + judge)
            })?;
        let ref_type = *row.get(9)?;
        let ref_id = i32_at(row, 12)?;
        Some(match ref_type {
            0 => Behavior::Attack {
                atk: ref_id,
                hits: self.hits(ref_id),
            },
            1 => Behavior::Bullet(ref_id),
            other => Behavior::Other(other, ref_id),
        })
    }

    /// The AtkParam_Npc row a bullet hits with (BulletParam's first field)
    /// and its hits; bullet hits usually have no dummy polys of their own.
    pub fn bullet_hits(&self, bullet: i32) -> (Option<i32>, Vec<Hit>) {
        let Some(row) = self.bullet.as_ref().and_then(|b| b.row(bullet)) else {
            return (None, Vec::new());
        };
        let atk = i32_at(row, 0).filter(|a| *a > 0);
        let hits = atk.map(|a| self.hits_any(a)).unwrap_or_default();
        (atk, hits)
    }

    /// BulletParam row ids, for diagnostics.
    pub fn bullet_ids(&self) -> Vec<i32> {
        self.bullet
            .as_ref()
            .map(|b| b.ids().to_vec())
            .unwrap_or_default()
    }

    /// The [`Element`] an AtkParam_Npc row deals (Elden Ring: `atkPhys`,
    /// `atkMag`, `atkFire`, `atkThun` and `atkDark`); `None` when it deals no
    /// damage or the layout is unknown.
    pub fn atk_element(&self, atk: i32) -> Option<Element> {
        if self.layout != Layout::Er {
            return None;
        }
        let row = self.atk.row(atk).filter(|r| r.len() == 456)?;
        let at = |o| i16_at(row, o).unwrap_or(0).max(0);
        let (element, most) = [
            (Element::Magic, at(0x52)),
            (Element::Fire, at(0x54)),
            (Element::Lightning, at(0x56)),
            (Element::Holy, at(0x188)),
        ]
        .into_iter()
        .max_by_key(|(_, v)| *v)?;
        if most > 0 {
            Some(element)
        } else {
            (at(0x50) > 0).then_some(Element::Physical)
        }
    }

    /// A raw AtkParam_Npc row, for diagnostics.
    pub fn atk_row(&self, atk: i32) -> Option<&[u8]> {
        self.atk.row(atk)
    }

    /// A BulletParam row's raw bytes, for diagnostics.
    pub fn bullet_row(&self, bullet: i32) -> Option<&[u8]> {
        self.bullet.as_ref().and_then(|b| b.row(bullet))
    }

    /// Bullets this bullet creates (Elden Ring only, where the offsets are
    /// checked against Paramdex's `BULLET_PARAM_ST`, row size 0x110):
    /// `HitBulletID` (spawned where it hits or runs out, usually the
    /// explosion) and `intervalCreateBulletId` (spawned along its flight).
    pub fn bullet_children(&self, bullet: i32) -> Vec<(BulletChild, i32)> {
        const HIT_BULLET: usize = 0x68;
        const INTERVAL_BULLET: usize = 0xAC;
        const ROW_SIZE: usize = 0x110;
        if self.layout != Layout::Er {
            return Vec::new();
        }
        let Some(row) = self.bullet.as_ref().and_then(|b| b.row(bullet)) else {
            return Vec::new();
        };
        if row.len() != ROW_SIZE {
            return Vec::new();
        }
        [
            (BulletChild::OnHit, HIT_BULLET),
            (BulletChild::Along, INTERVAL_BULLET),
        ]
        .into_iter()
        .filter_map(|(kind, at)| {
            i32_at(row, at)
                .filter(|id| *id > 0 && *id != bullet)
                .map(|id| (kind, id))
        })
        .collect()
    }

    /// A bullet's own `hitRadius` and `hitRadiusMax` (Elden Ring, same
    /// checked layout as [`Self::bullet_children`]); zeros elsewhere.
    pub fn bullet_radius(&self, bullet: i32) -> (f32, f32) {
        if self.layout != Layout::Er {
            return (0.0, 0.0);
        }
        let Some(row) = self.bullet_row(bullet).filter(|r| r.len() == 0x110) else {
            return (0.0, 0.0);
        };
        let get = |at| {
            f32_at(row, at)
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or(0.0)
        };
        (get(0x44), get(0x48))
    }

    /// A bullet's [`Flight`] (Elden Ring, same checked layout as
    /// [`Self::bullet_children`]); defaults elsewhere.
    pub fn bullet_flight(&self, bullet: i32) -> Flight {
        if self.layout != Layout::Er {
            return Flight::default();
        }
        let Some(row) = self.bullet_row(bullet).filter(|r| r.len() == 0x110) else {
            return Flight::default();
        };
        let get = |at| {
            f32_at(row, at)
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or(0.0)
        };
        let angle = |at| i16_at(row, at).unwrap_or(0) as f32;
        let dist = get(0x14);
        Flight {
            life: get(0x10),
            dist: if dist >= 999.0 { 0.0 } else { dist },
            speed: get(0x28),
            speed_max: get(0x34),
            accel_time: get(0x3C),
            spread_time: get(0x4C),
            count: (i16_at(row, 0x80).unwrap_or(1) as u16).clamp(1, 64),
            angle: angle(0x84),
            angle_step: angle(0x86),
            pitch: row.get(0x90).map_or(0.0, |b| *b as i8 as f32),
            interval: (get(0xB0) + get(0xB4)) / 2.0,
            sfx: i32_at(row, 0x04).filter(|id| *id > 0).unwrap_or(0),
        }
    }

    /// A bullet and everything it leads to (child bullets, a few levels
    /// deep), each with the attack it hits with and that attack's hits.
    pub fn bullet_tree(&self, bullet: i32) -> Vec<BulletNode> {
        let mut out = Vec::new();
        let mut queue = vec![(None, None, bullet, 0usize)];
        while let Some((via, parent, id, depth)) = queue.pop() {
            if out.iter().any(|n: &BulletNode| n.bullet == id) || out.len() >= 16 {
                continue;
            }
            let (atk, hits) = self.bullet_hits(id);
            let (radius, radius_max) = self.bullet_radius(id);
            out.push(BulletNode {
                bullet: id,
                via,
                parent,
                atk,
                hits,
                radius,
                radius_max,
                flight: self.bullet_flight(id),
                element: atk.and_then(|atk| self.atk_element(atk)),
            });
            if depth < 4 {
                let index = out.len() - 1;
                for (kind, child) in self.bullet_children(id) {
                    queue.push((Some(kind), Some(index), child, depth + 1));
                }
            }
        }
        out
    }

    /// Hits of an AtkParam_Npc row including those without dummy polys.
    fn hits_any(&self, atk: i32) -> Vec<Hit> {
        let Some(row) = self.atk.row(atk) else {
            return Vec::new();
        };
        let n = if self.layout == Layout::Ds1 { 4 } else { 16 };
        (0..n)
            .filter_map(|i| {
                let (r, d1, d2) = if i < 4 {
                    (
                        f32_at(row, i * 4)?,
                        i16_at(row, 0x2C + i * 2)?,
                        i16_at(row, 0x34 + i * 2)?,
                    )
                } else {
                    let j = i - 4;
                    (
                        f32_at(row, 0x108 + j * 4)?,
                        i16_at(row, 0x138 + j * 2)?,
                        i16_at(row, 0x150 + j * 2)?,
                    )
                };
                (r > 0.0).then_some(Hit {
                    radius: r,
                    dmy1: d1,
                    dmy2: d2,
                })
            })
            .collect()
    }

    /// A common behavior (TAE event 5): the variation's row, else the
    /// shared one (variation 0).
    pub fn common_behavior(&self, variation: i32, judge: i32) -> Option<Behavior> {
        self.behavior(variation, judge)
            .or_else(|| self.behavior(0, judge))
    }

    /// Hit spheres/capsules of an AtkParam_Npc row.
    pub fn hits(&self, atk: i32) -> Vec<Hit> {
        let Some(row) = self.atk.row(atk) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut push = |radius: Option<f32>, d1: Option<i16>, d2: Option<i16>| {
            if let (Some(radius), Some(dmy1), Some(dmy2)) = (radius, d1, d2)
                && radius > 0.0
                && dmy1 >= 0
            {
                out.push(Hit { radius, dmy1, dmy2 });
            }
        };
        for i in 0..4 {
            push(
                f32_at(row, i * 4),
                i16_at(row, 0x2C + i * 2),
                i16_at(row, 0x34 + i * 2),
            );
        }
        if self.layout != Layout::Ds1 {
            for i in 0..12 {
                push(
                    f32_at(row, 0x108 + i * 4),
                    i16_at(row, 0x138 + i * 2),
                    i16_at(row, 0x150 + i * 2),
                );
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::Param;

    /// A short-format PARAM with `rows` (id, offset) and `len` total bytes.
    fn param(rows: &[(i32, u32)], len: usize) -> Vec<u8> {
        let mut data = vec![0u8; len.max(0x30 + rows.len() * 12 + 1)];
        data[0x0A..0x0C].copy_from_slice(&(rows.len() as u16).to_le_bytes());
        for (i, (id, offset)) in rows.iter().enumerate() {
            let at = 0x30 + i * 12;
            data[at..at + 4].copy_from_slice(&id.to_le_bytes());
            data[at + 4..at + 8].copy_from_slice(&offset.to_le_bytes());
        }
        data
    }

    #[test]
    fn rows_are_read() {
        let data = param(&[(10, 0x60), (20, 0x70)], 0x80);
        let p = Param::parse(data).unwrap();
        assert_eq!(p.ids(), &[10, 20]);
        assert_eq!(p.row(20).unwrap().len(), 0x10);
    }

    #[test]
    fn rows_past_the_end_are_rejected() {
        assert!(Param::parse(param(&[(1, 0x60), (2, 0x7FFF_FFF0)], 0x80)).is_err());
        assert!(Param::parse(param(&[(1, 0x60), (2, 0x60)], 0x80)).is_err());
        // A row offset pointing into the header/row table.
        assert!(Param::parse(param(&[(1, 0x10), (2, 0x60)], 0x80)).is_err());
    }

    #[test]
    fn truncated_row_table_is_rejected() {
        let mut data = param(&[(1, 0x60)], 0x41);
        data[0x0A..0x0C].copy_from_slice(&500u16.to_le_bytes());
        assert!(Param::parse(data).is_err());
    }
}
