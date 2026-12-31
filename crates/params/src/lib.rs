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
use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::NoPadding};
use anyhow::{Context, Result, anyhow, bail, ensure};
use rustc_hash::FxHashMap;
use veyveytool_formats::reader::{Reader, decode_utf16le, find_utf16_nul, shift_jis};
use veyveytool_formats::{bnd, budget::Budget, dcx};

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
    rows: FxHashMap<i32, usize>,
    ids: Vec<i32>,
    size: usize,
    data: Vec<u8>,
    names: FxHashMap<i32, String>,
}

/// What the names of a table's rows may take together.
const MAX_NAMES: usize = 64 << 20;

impl Param {
    pub fn parse(data: Vec<u8>) -> Result<Self> {
        Self::parse_inner(data, true)
    }

    fn parse_inner(data: Vec<u8>, load_names: bool) -> Result<Self> {
        ensure!(data.len() > 0x40, "PARAM too short");
        ensure!(data[0x2C] == 0, "big-endian PARAMs are not supported");
        let f2d = data[0x2D];
        let unicode = data[0x2E] != 0;
        let long = f2d & 0x04 != 0;
        let int_data = f2d & 0x01 != 0 && f2d & 0x02 != 0;
        let count = u16::from_le_bytes([data[0x0A], data[0x0B]]) as usize;
        let at = if long || int_data { 0x40 } else { 0x30 };
        let width = if long { 24 } else { 12 };
        ensure!(
            count <= data.len().saturating_sub(at) / width,
            "truncated PARAM row table"
        );
        let table_end = at + count * width;
        let mut rows = FxHashMap::with_capacity_and_hasher(count, Default::default());
        let mut ids = Vec::with_capacity(count);
        let mut names = if load_names {
            FxHashMap::with_capacity_and_hasher(count, Default::default())
        } else {
            FxHashMap::default()
        };
        let mut first_offset = 0usize;
        let mut second_offset = 0usize;
        let mut max_offset = 0usize;
        let mut single_name_at: Option<usize> = None;
        // Rows can share a name.
        let budget = Budget::new(MAX_NAMES);
        let reader = Reader::new(&data);

        let mut handle_row = |idx: usize, id: i32, offset: usize, name_at: usize| -> Result<()> {
            if offset < table_end {
                bail!("PARAM row at {offset:#x} overlaps the row table (ends {table_end:#x})");
            }
            if idx == 0 {
                first_offset = offset;
                if count == 1 && name_at > 0 {
                    single_name_at = Some(name_at);
                }
            } else if idx == 1 {
                second_offset = offset;
            }
            if offset > max_offset {
                max_offset = offset;
            }
            if load_names
                && name_at > 0
                && let Some(bytes) = data.get(name_at..)
            {
                if unicode {
                    let end = find_utf16_nul(bytes).unwrap_or(bytes.len() & !1);
                    if end > 0 {
                        budget.take(end)?;
                        let name = decode_utf16le(&bytes[..end]);
                        if !name.trim().is_empty() {
                            names.insert(id, name);
                        }
                    }
                } else if let Ok(raw) = reader.cstr_bytes_at(name_at)
                    && !raw.is_empty()
                {
                    budget.take(raw.len())?;
                    let name = shift_jis(raw);
                    if !name.trim().is_empty() {
                        names.insert(id, name);
                    }
                }
            }
            rows.insert(id, offset);
            ids.push(id);
            Ok(())
        };

        let table = &data[at..table_end];
        if long {
            for (idx, chunk) in table.as_chunks::<24>().0.iter().enumerate() {
                let id = i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                let offset = u64::from_le_bytes([
                    chunk[8], chunk[9], chunk[10], chunk[11], chunk[12], chunk[13], chunk[14],
                    chunk[15],
                ]) as usize;
                let name_at = u64::from_le_bytes([
                    chunk[16], chunk[17], chunk[18], chunk[19], chunk[20], chunk[21], chunk[22],
                    chunk[23],
                ]) as usize;
                handle_row(idx, id, offset, name_at)?;
            }
        } else {
            for (idx, chunk) in table.as_chunks::<12>().0.iter().enumerate() {
                let id = i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                let offset = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as usize;
                let name_at =
                    u32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]) as usize;
                handle_row(idx, id, offset, name_at)?;
            }
        }

        // Row data sits between the row table and the names that follow it.
        let size = match count {
            0 => 0,
            1 => {
                // Trailing strings: row name, the header's strings offset and, with
                // OffsetParamType, the param type string.
                let strings = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
                let type_offset = (f2d & 0x80 != 0)
                    .then(|| u64::from_le_bytes(data[0x10..0x18].try_into().unwrap_or_default()))
                    .and_then(|o| usize::try_from(o).ok());
                single_name_at
                    .into_iter()
                    .chain([strings])
                    .chain(type_offset)
                    .filter(|&n| n > first_offset && n <= data.len())
                    .min()
                    .unwrap_or(data.len())
                    .saturating_sub(first_offset)
            }
            _ => second_offset.saturating_sub(first_offset),
        };
        ensure!(
            count == 0 || size > 0,
            "PARAM row stride is zero (rows at {first_offset:#x} and {:#x})",
            if count >= 2 {
                second_offset
            } else {
                first_offset
            }
        );
        if count > 0
            && max_offset
                .checked_add(size)
                .is_none_or(|end| end > data.len())
        {
            bail!(
                "PARAM row at {max_offset:#x} (stride {size:#x}) is past the end ({:#x})",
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

pub mod overworld;
pub mod paramdef;
mod regulation;
pub mod table;
pub mod text;
pub use regulation::{decrypt_regulation, decrypt_regulation_raw, encrypt_regulation};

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
    /// `false` when that attack does nothing to who it touches, see [`GameParams::can_hurt`].
    /// Those only carry other bullets.
    pub can_hurt: bool,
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
    /// The speed it is fired with (`initVellocity`), in m/s. It never is outside of
    /// `speed_min` and `speed_max` (`minVellocity`, `maxVellocity`), not even while it is fired
    /// or falls.
    pub speed: f32,
    pub speed_min: f32,
    pub speed_max: f32,
    /// Meters that it flies in range (`dist`), after which it is out of range.
    pub range: f32,
    /// How much faster it gets, in m/s², in range and out of it (`accelInRange`,
    /// `accelOutRange`), from `accel_after` seconds on (`accelTime`).
    pub accel: [f32; 2],
    pub accel_after: f32,
    /// How it falls, in m/s², in range and out of it (`gravityInRange`, `gravityOutRange`).
    pub gravity: [f32; 2],
    /// Whether it goes on through walls and the ground (`isPenetrateMap`).
    pub is_ghost: bool,
    /// Seconds to grow from `radius` to `radius_max` (`spreadTime`).
    pub spread_time: f32,
    /// Whether it is fired level, whatever the direction it comes from (an `EmittePosType` of
    /// 2).
    pub is_level: bool,
    /// It is fired at the target, but at most this many degrees away from the direction it
    /// comes from (`lockShootLimitAng`). At 0 it isn't aimed.
    pub aim_limit: f32,
    /// How far above the chest of the target it aims, in meters (`targetYOffsetRange`).
    pub aim_above: f32,
    /// Bullets fired at once (`numShoot`). They are turned to the right by `angle` (`shootAngle`)
    /// and up by `pitch` (`shootAngleXZ`), and each of them by another `angle_step` and
    /// `pitch_step` (`shootAngleInterval`, `shootAngleXInterval`), in degrees.
    pub count: u16,
    pub angle: f32,
    pub angle_step: f32,
    pub pitch: f32,
    pub pitch_step: f32,
    /// How many degrees there are between the outermost directions that chance can turn it to,
    /// to the side and up (`shootAngleYMaxRandom`, `shootAngleXMaxRandom`).
    pub scatter: [f32; 2],
    /// Whether what it leaves behind starts as fast as it was (`isInheritSpeedToChild`).
    pub passes_speed: bool,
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
            speed: 0.0,
            speed_min: 0.0,
            speed_max: f32::INFINITY,
            range: 0.0,
            accel: [0.0; 2],
            accel_after: 0.0,
            gravity: [0.0; 2],
            is_ghost: false,
            spread_time: 0.0,
            is_level: false,
            aim_limit: 0.0,
            aim_above: 0.0,
            count: 1,
            angle: 0.0,
            angle_step: 0.0,
            pitch: 0.0,
            pitch_step: 0.0,
            scatter: [0.0; 2],
            passes_speed: false,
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

/// How an enemy moves among others.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stature {
    /// How fast it turns while its animation doesn't say, in degrees per second.
    pub turns: f32,
    /// The room it takes up among other characters, in metres.
    pub height: f32,
    pub radius: f32,
    /// Whether it is stopped by other characters as a whole. The others have a body for each
    /// limb.
    pub is_one_body: bool,
}

/// How far a hit throws whoever it hits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knockback {
    /// In metres, when the attacker looks straight at them.
    pub distance: f32,
    /// How many seconds they go at an even speed, and how many they slow down for.
    pub holds: f32,
    pub slows: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NpcBinding {
    pub row: i32,
    pub variation: i32,
    pub think: Option<i32>,
    pub name: Option<String>,
    /// Added to every animation number, for enemies that share a model's
    /// files but not its moves. The second goes before the first, and zero
    /// adds nothing.
    pub animation_offsets: [u32; 2],
}

pub struct GameParams {
    pub layout: Layout,
    atk: Param,
    /// The attacks of players.
    own_atk: Option<Param>,
    behavior: Param,
    knockback: Option<Param>,
    npc: Option<Param>,
    bullet: Option<Param>,
    think: Option<Param>,
}

#[inline]
fn matches_param_name(entry: &bnd::BinderEntry<'_>, with_ext: &[u8], bare: &[u8]) -> bool {
    entry.file_name_eq_ascii_ci(with_ext) || entry.file_name_eq_ascii_ci(bare)
}

impl GameParams {
    /// From the parameter binder (`.parambnd` or a decrypted regulation).
    pub fn from_binder(data: &[u8], layout: Layout) -> Result<Self> {
        bnd::with_entries(data, |entries| {
            // A missing table is None; a present table that fails to parse is an error.
            let load = |with_ext: &[u8], bare: &[u8], load_names: bool| -> Result<Option<Param>> {
                let Some(entry) = entries
                    .iter()
                    .find(|e| matches_param_name(e, with_ext, bare))
                else {
                    return Ok(None);
                };
                Param::parse_inner(entry.data_vec()?, load_names)
                    .map(Some)
                    .with_context(|| format!("read {}", entry.name()))
            };
            Ok(Self {
                layout,
                atk: load(b"atkparam_npc.param", b"atkparam_npc", false)?
                    .context("no AtkParam_Npc in the parameters")?,
                own_atk: load(b"atkparam_pc.param", b"atkparam_pc", false)?,
                knockback: load(b"knockbackparam.param", b"knockbackparam", false)?,
                behavior: load(b"behaviorparam.param", b"behaviorparam", false)?
                    .context("no BehaviorParam in the parameters")?,
                npc: load(b"npcparam.param", b"npcparam", true)?,
                // Elden Ring names it Bullet.param; the older games BulletParam.param.
                bullet: match load(b"bulletparam.param", b"bulletparam", false)? {
                    Some(bullet) => Some(bullet),
                    None => load(b"bullet.param", b"bullet", false)?,
                },
                think: load(b"npcthinkparam.param", b"npcthinkparam", false)?,
            })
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
            animation_offsets: [0x7C, 0xC0]
                .map(|field| i32_at(row, start + field))
                .map(|offset| offset.and_then(|n| u32::try_from(n).ok()).unwrap_or(0)),
        })
    }

    pub fn battle_id(&self, think: i32) -> Option<u32> {
        let start = if self.layout == Layout::Er { 4 } else { 0 };
        let row = self.think.as_ref()?.row(think)?;
        u32::try_from(i32_at(row, start + 4)?)
            .ok()
            .filter(|id| *id > 0)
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
        npc.ids()
            .iter()
            .copied()
            .filter(|id| *id as u32 / div == chr)
            .min()
            .and_then(|id| npc.row(id))
            .and_then(|row| i32_at(row, at))
            .filter(|v| *v > 0)
            .unwrap_or(chr as i32)
    }

    /// Model mask groups shown by default (NpcParam modelDispMask bits of
    /// the model's first row): 16 in DS1, 32 in DS3/ER.
    pub fn draw_mask(&self, chr: u32) -> Option<Vec<u8>> {
        let div = match self.layout {
            Layout::Er => 10_000,
            _ => 100,
        };
        let ids = self.npc.as_ref()?.ids().iter().copied();
        self.draw_mask_of(ids.filter(|id| *id as u32 / div == chr).min()?)
    }

    /// How far an enemy's body reaches around its middle, in meters. Its script
    /// measures from there.
    pub fn hit_radius(&self, npc: i32) -> Option<f32> {
        let start = match self.layout {
            Layout::Ds1 => return None,
            Layout::Ds3 => 0,
            Layout::Er => 4,
        };
        let row = self.npc.as_ref()?.row(npc)?;
        f32_at(row, start + 0x14).filter(|radius| radius.is_finite() && *radius > 0.)
    }

    /// How an enemy moves among others (Elden Ring only).
    pub fn stature(&self, npc: i32) -> Option<Stature> {
        const TURNS: usize = 0x10;
        const BODIES: usize = 0x3C;
        const HEIGHT: usize = 0x154;
        const RADIUS: usize = 0x158;
        /// Of the values of the field, the one that stands for a single body.
        const ONE: u8 = 0;
        if self.layout != Layout::Er {
            return None;
        }
        let row = self.npc.as_ref()?.row(npc)?;
        Some(Stature {
            turns: f32_at(row, TURNS)?,
            height: f32_at(row, HEIGHT)?,
            radius: f32_at(row, RADIUS)?,
            is_one_body: *row.get(BODIES)? == ONE,
        })
    }

    /// The special effects an enemy starts with.
    pub fn starting_effects(&self, npc: i32) -> Vec<i64> {
        // The first eight have their own place, later games added more.
        let more = match self.layout {
            Layout::Ds1 => 0..0,
            Layout::Ds3 => 0x174..0x194,
            Layout::Er => 0x1E4..0x244,
        };
        let start = if self.layout == Layout::Er { 4 } else { 0 };
        let Some(row) = self.npc.as_ref().and_then(|npcs| npcs.row(npc)) else {
            return Vec::new();
        };
        (0x48..0x68usize)
            .chain(more)
            .step_by(4)
            .filter_map(|field| i32_at(row, start + field))
            .filter(|effect| *effect > 0)
            .map(i64::from)
            .collect()
    }

    /// The same of one NpcParam row: enemies that share a model show
    /// different parts of it.
    pub fn draw_mask_of(&self, npc: i32) -> Option<Vec<u8>> {
        let start = if self.layout == Layout::Er { 4 } else { 0 };
        let row = self.npc.as_ref()?.row(npc)?;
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
        // Both numbers come from the game's files, and may be anything.
        let row = |variation: i32| {
            let first = variation.checked_mul(1000)?.checked_add(200_000_000)?;
            self.behavior.row(first.checked_add(judge)?)
        };
        // Variants often reuse the base variation's behaviors.
        let row = row(variation).or_else(|| row(variation / 100 * 100))?;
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

    /// Whether an AtkParam_Npc row starts a grab (`throwTypeId`).
    pub fn throws(&self, atk: i32) -> bool {
        let id = self.atk.row(atk).and_then(|row| i16_at(row, 0x68));
        id.is_some_and(|id| id > 0)
    }

    /// How an AtkParam_Npc row hits (`atkAttribute`): 1 blunt, 2 thrust,
    /// 3 slash.
    pub fn blow(&self, atk: i32) -> Option<u8> {
        self.atk.row(atk)?.get(0x75).copied()
    }

    /// The [`Element`] an AtkParam_Npc row deals (`atkPhys`, `atkMag`,
    /// `atkFire`, `atkThun` and in Elden Ring `atkDark`); `None` when it
    /// deals no damage or the layout is unknown.
    pub fn atk_element(&self, atk: i32) -> Option<Element> {
        let known = self.layout != Layout::Er;
        let row = self.atk.row(atk).filter(|r| known || r.len() == 456)?;
        let holy_known = self.layout == Layout::Er;
        let at = |o| match o {
            0x188 if !holy_known => 0,
            _ => i16_at(row, o).unwrap_or(0).max(0),
        };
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

    /// Whether an AtkParam_Npc row does anything to who it touches: deals damage,
    /// makes them flinch or grabs them. True when the layout is unknown.
    pub fn can_hurt(&self, atk: i32) -> bool {
        const THROW_TYPE: usize = 0x68;
        const DAMAGE_LEVEL: usize = 0x72;
        let Some(row) = self.atk.row(atk) else {
            return false;
        };
        if self.layout != Layout::Er || row.len() != 456 {
            return true;
        }
        self.atk_element(atk).is_some()
            || row[DAMAGE_LEVEL] > 0
            || i16_at(row, THROW_TYPE).is_some_and(|kind| kind != 0)
    }

    /// Whether an AtkParam_Npc row also hits whoever is dodging. False when the layout is
    /// unknown.
    pub fn ignores_dodges(&self, atk: i32) -> bool {
        self.atk_flag(atk, 0x7E, 7)
    }

    /// Whether an AtkParam_Npc row goes through whoever is in the air. False when the
    /// layout is unknown.
    pub fn spares_jumps(&self, atk: i32) -> bool {
        self.atk_flag(atk, 0x18A, 3)
    }

    /// How far an AtkParam_Npc row throws who it hits (Elden Ring only). `None` when it
    /// doesn't.
    pub fn knockback(&self, atk: i32) -> Option<Knockback> {
        /// The row of the times that the game goes by.
        const TIMES: i32 = 1;
        const SLOWS: usize = 0x3C;
        const DAMAGE_LEVEL: usize = 0x72;
        let distance = self.knockback_distance(&self.atk, atk)?;
        // The times stand in another order than the levels of damage.
        let column = match self.atk.row(atk)?[DAMAGE_LEVEL] {
            level @ 1..=3 => usize::from(level),
            4 => 5,
            5 => 8,
            6 => 6,
            7 => 4,
            8 => 0,
            9 => 7,
            11 => 9,
            _ => return None,
        };
        let times = self.knockback.as_ref()?.row(TIMES)?;
        let (holds, slows) = (
            f32_at(times, column * 4)?,
            f32_at(times, SLOWS + column * 4)?,
        );
        (holds + slows > 0.).then_some(Knockback {
            distance,
            holds,
            slows,
        })
    }

    /// How far an AtkParam_Pc row pushes the player back from what it hits, in metres
    /// (Elden Ring only).
    pub fn own_knockback(&self, atk: i32) -> Option<f32> {
        self.knockback_distance(self.own_atk.as_ref()?, atk)
    }

    fn knockback_distance(&self, attacks: &Param, atk: i32) -> Option<f32> {
        const DISTANCE: usize = 0x10;
        let row = attacks.row(atk);
        let row = row.filter(|row| self.layout == Layout::Er && row.len() == 456)?;
        f32_at(row, DISTANCE).filter(|distance| *distance > 0.)
    }

    fn atk_flag(&self, atk: i32, byte: usize, bit: u8) -> bool {
        let row = self.atk.row(atk);
        row.is_some_and(|row| {
            self.layout == Layout::Er && row.len() == 456 && row[byte] >> bit & 1 != 0
        })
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
        let signed = |at| f32_at(row, at).filter(|v| v.is_finite()).unwrap_or(0.0);
        let angle = |at| i16_at(row, at).unwrap_or(0) as f32;
        // `EmittePosType`, where it is created. Only what comes from a point of the shooter's
        // body or from around the target is aimed.
        let place = row[0x9A] >> 3 & 7;
        let is_aimed = matches!(place, 0 | 2 | 4);
        Flight {
            life: get(0x10),
            speed: get(0x28),
            speed_min: get(0x38),
            speed_max: get(0x34),
            range: get(0x14),
            accel: [signed(0x2C), signed(0x30)],
            accel_after: get(0x3C),
            gravity: [signed(0x1C), signed(0x20)],
            is_ghost: row[0x9B] & 1 != 0,
            spread_time: get(0x4C),
            is_level: place == 2,
            aim_limit: if is_aimed { f32::from(row[0x91]) } else { 0.0 },
            aim_above: signed(0xA0),
            count: (i16_at(row, 0x80).unwrap_or(1) as u16).clamp(1, 64),
            angle: angle(0x84),
            angle_step: angle(0x86),
            pitch: f32::from(row[0x90] as i8),
            pitch_step: angle(0x88),
            scatter: [get(0xA4), get(0xA8)],
            passes_speed: row[0xC3] & 1 != 0,
            interval: (get(0xB0) + get(0xB4)) / 2.0,
            sfx: i32_at(row, 0x04).filter(|id| *id > 0).unwrap_or(0),
        }
    }

    /// A bullet and everything it leads to, each with the attack it hits with
    /// and that attack's hits. A bullet that comes up again is left out.
    pub fn bullet_tree(&self, bullet: i32) -> Vec<BulletNode> {
        /// The longest chain in Elden Ring has 86.
        const MOST: usize = 128;
        let mut out = Vec::new();
        let mut queue = vec![(None, None, bullet)];
        while let Some((via, parent, id)) = queue.pop() {
            if out.iter().any(|n: &BulletNode| n.bullet == id) || out.len() >= MOST {
                continue;
            }
            let (atk, hits) = self.bullet_hits(id);
            let (radius, radius_max) = self.bullet_radius(id);
            out.push(BulletNode {
                bullet: id,
                via,
                parent,
                atk,
                can_hurt: atk.is_none_or(|atk| self.can_hurt(atk)),
                hits,
                radius,
                radius_max,
                flight: self.bullet_flight(id),
                element: atk.and_then(|atk| self.atk_element(atk)),
            });
            let index = out.len() - 1;
            for (kind, child) in self.bullet_children(id) {
                queue.push((Some(kind), Some(index), child));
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
mod tests;
