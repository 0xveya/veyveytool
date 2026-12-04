//! TAE ("TimeAct") files: per-animation event timelines. Events mark hitbox
//! windows, invincibility, cancels, sounds and effects, which is what the
//! inspector draws as an attack timeline.
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use veyveytool_formats::reader::Reader;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Flavor {
    /// DeS, DS1 and DSR (32-bit offsets, version 0x1000B).
    Ds1,
    /// BB, DS3 (64-bit, 0x1000C).
    Ds3,
    /// DS2 SotFS: the DS3 layout with its own event ids (set by the reader
    /// that knows the game; the file itself looks like DS3's).
    Ds2,
    /// Sekiro, Elden Ring (64-bit, 0x1000D).
    Sekiro,
}

#[derive(Clone, Debug, Serialize)]
pub struct Event {
    pub kind: i32,
    /// Seconds from the start of the animation.
    pub start: f32,
    pub end: f32,
    /// The first parameter bytes (enough for flag types and attack ids).
    pub params: Vec<u8>,
}

impl Event {
    pub fn param_i32(&self, index: usize) -> Option<i32> {
        let at = index * 4;
        self.params
            .get(at..at + 4)
            .map(|b| i32::from_le_bytes(b.try_into().expect("4 bytes")))
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Animation {
    pub id: u64,
    pub events: Vec<Event>,
}

impl Animation {
    /// Length implied by the events (TAE stores no duration).
    pub fn length(&self) -> f32 {
        self.events
            .iter()
            .map(|e| if e.end > 1000.0 { e.start } else { e.end })
            .fold(0.0, f32::max)
    }

    /// Where the interesting part ends: the last attack, defense or cancel
    /// event plus a little, so whole-animation helpers (facing, twist,
    /// additive layers) do not shrink the hit windows on a timeline.
    pub fn active_length(&self, flavor: Flavor) -> f32 {
        let key = self
            .events
            .iter()
            .filter(|e| {
                !matches!(
                    describe(e, flavor).1,
                    Category::Movement | Category::Other | Category::Effect | Category::Sound
                )
            })
            .map(|e| if e.end > 1000.0 { e.start } else { e.end })
            .fold(0.0, f32::max);
        if key > 0.0 {
            (key + 0.5).min(self.length().max(key))
        } else {
            self.length()
        }
    }

    /// "a00_3000"-style name used by the game's HKX files.
    pub fn name(&self, flavor: Flavor) -> String {
        match flavor {
            Flavor::Ds1 => format!("a{:02}_{:04}", self.id / 10000, self.id % 10000),
            _ => format!("a{:03}_{:06}", self.id / 1_000_000, self.id % 1_000_000),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Tae {
    pub id: i32,
    pub flavor: Flavor,
    pub animations: Vec<Animation>,
}

pub fn parse(data: &[u8]) -> Result<Tae> {
    let mut r = Reader::new(data);
    r.magic(b"TAE ")?;
    let big = r.u8()? == 1;
    r.big_endian = big;
    r.skip(2)?;
    let wide = r.u8()? == 0xFF;
    let version = r.i32()?;
    let flavor = match (version, wide) {
        (0x1000B | 0x1000A | 0x10000, false) => Flavor::Ds1,
        (0x1000C, true) => Flavor::Ds3,
        (0x1000D, true) => Flavor::Sekiro,
        (0x1000B, true) => bail!("Demon's Souls Remastered TAE is not supported"),
        _ => bail!("unsupported TAE version {version:#x} (64-bit: {wide})"),
    };
    let id = r.i32_at(0x50)?;
    let count = r.i32_at(0x54)?;
    ensure!((0..100_000).contains(&count), "bad animation count {count}");
    let mut cursor = if wide {
        r.u64_at(0x58)?
    } else {
        u64::from(r.u32_at(0x58)?)
    } as usize;
    let size = if wide { 8 } else { 4 };
    let mut animations = Vec::with_capacity(count as usize);
    for _ in 0..count {
        r.seek(cursor)?;
        let anim_id = r.varint(wide)?;
        let offset = r.varint(wide)? as usize;
        cursor = r.pos();
        animations.push(Animation {
            id: anim_id,
            events: read_events(&r, offset, flavor, wide, size)
                .with_context(|| format!("animation {anim_id}"))?,
        });
    }
    Ok(Tae {
        id,
        flavor,
        animations,
    })
}

fn read_events(
    r: &Reader,
    offset: usize,
    flavor: Flavor,
    wide: bool,
    size: usize,
) -> Result<Vec<Event>> {
    let mut a = r.clone();
    a.seek(offset)?;
    let (count, headers) = if flavor == Flavor::Ds1 {
        let count = a.i32()?;
        let headers = a.varint(wide)?;
        (count, headers)
    } else {
        let headers = a.varint(wide)?;
        a.skip(size * 3)?;
        (a.i32()?, headers)
    };
    ensure!((0..10_000).contains(&count), "bad event count {count}");
    let mut events = Vec::with_capacity(count as usize);
    for i in 0..count as usize {
        let mut h = r.clone();
        h.seek(headers as usize + i * size * 3)?;
        let start_at = h.varint(wide)? as usize;
        let end_at = h.varint(wide)? as usize;
        let data_at = h.varint(wide)? as usize;
        let start = r.f32_at(start_at)?;
        let end = r.f32_at(end_at)?;
        let kind = r.i32_at(data_at)?;
        let params_field = data_at + size;
        let params_at = if wide {
            r.u64_at(params_field)?
        } else {
            u64::from(r.u32_at(params_field)?)
        } as usize;
        let params = if params_at == 0 {
            Vec::new()
        } else {
            let len = 16.min(r.len().saturating_sub(params_at));
            r.slice(params_at, len)?.to_vec()
        };
        events.push(Event {
            kind,
            start,
            end,
            params,
        });
    }
    events.sort_by(|a, b| a.start.total_cmp(&b.start));
    Ok(events)
}

/// What an event means for someone learning a fight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, PartialOrd, Ord)]
pub enum Category {
    Hitbox,
    Projectile,
    Invincible,
    SuperArmor,
    Parry,
    Cancel,
    Movement,
    Effect,
    Sound,
    Other,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Self::Hitbox => "Hitbox",
            Self::Projectile => "Projectile",
            Self::Invincible => "Invincible",
            Self::SuperArmor => "Hyper armor",
            Self::Parry => "Parry",
            Self::Cancel => "Cancel window",
            Self::Movement => "Movement",
            Self::Effect => "Effect",
            Self::Sound => "Sound",
            Self::Other => "Other",
        }
    }
}

/// Name and category of a Dark Souls (DS1/DSR) event, using the type ids and
/// ChrActionFlag values documented by DSAnimStudio's DS1 template.
pub fn ds1_event(event: &Event) -> (String, Category) {
    describe(event, Flavor::Ds1)
}

/// Name and category of an event. The common ids (action flags, attacks,
/// bullets, effects, sounds, turn speed) are shared by every game; DS3,
/// Sekiro and Elden Ring add poise, aiming and root-motion events.
pub fn describe(event: &Event, flavor: Flavor) -> (String, Category) {
    if flavor == Flavor::Ds2 {
        // DSAnimStudio's SotFS template names only a few ids; 2200 lines up
        // with the impact of every swing checked but is not confirmed.
        return match event.kind {
            2200 => ("Attack window (unconfirmed)".into(), Category::Hitbox),
            2202 => (
                format!("Bullet {}", event.param_i32(0).unwrap_or(-1)),
                Category::Projectile,
            ),
            280100 => ("Turn rate".into(), Category::Movement),
            other => (format!("Event {other}"), Category::Other),
        };
    }
    if flavor != Flavor::Ds1 {
        let modern = match event.kind {
            131 | 132 => Some(("Sound".to_owned(), Category::Sound)),
            795 => Some(("Poise / hyper armor".to_owned(), Category::SuperArmor)),
            700 | 703 | 705 => Some(("Facing".to_owned(), Category::Movement)),
            707 => Some(("Attack aiming".to_owned(), Category::Movement)),
            760 => Some(("Root motion to target".to_owned(), Category::Movement)),
            601 => Some(("Additive anim".to_owned(), Category::Other)),
            237 => Some(("AI sound".to_owned(), Category::Sound)),
            _ => None,
        };
        if let Some(found) = modern {
            return found;
        }
    }
    let flag = event.param_i32(0).unwrap_or(-1);
    match event.kind {
        0 => {
            let (name, category) = match flag {
                8 | 67 | 68 | 94 => ("Invincible", Category::Invincible),
                24 => ("Super armor", Category::SuperArmor),
                45 => ("Super armor off", Category::SuperArmor),
                5 | 63 | 73 => ("Parry window", Category::Parry),
                3 => ("Guarding", Category::Other),
                7 => ("Turning disabled", Category::Movement),
                23 => ("AI combo continue", Category::Cancel),
                41 => ("Gap", Category::Cancel),
                42 => ("Sweet spot", Category::Other),
                59 => ("Weak spot", Category::Other),
                78 | 79 | 86 | 11 | 4 | 16 | 17 | 26 | 29 | 32 => ("Anim cancel", Category::Cancel),
                12 | 47 | 48 => ("Death state", Category::Other),
                27 => ("Ignore gravity", Category::Movement),
                _ => ("Action flag", Category::Other),
            };
            (format!("{name} ({flag})"), category)
        }
        1 => (
            format!("Attack #{}", event.param_i32(1).unwrap_or(-1)),
            Category::Hitbox,
        ),
        2 => (
            format!("Bullet (dummy {})", event.param_i32(0).unwrap_or(-1)),
            Category::Projectile,
        ),
        304 => ("Throw attack".into(), Category::Hitbox),
        5 => ("Common behavior".into(), Category::Hitbox),
        16 => ("Blend".into(), Category::Other),
        24 => ("Queue transition".into(), Category::Cancel),
        67 | 66 | 302 | 401 => (format!("SpEffect {}", flag), Category::Effect),
        96..=121 => ("FFX".into(), Category::Effect),
        128..=130 => ("Sound".into(), Category::Sound),
        144 | 145 => ("Camera rumble".into(), Category::Effect),
        224 => ("Turn speed".into(), Category::Movement),
        226 => ("Knockback %".into(), Category::Other),
        236 => ("Root motion reduction".into(), Category::Movement),
        303 => ("Play animation".into(), Category::Other),
        305 => ("Poise multiplier".into(), Category::SuperArmor),
        other => (format!("Event {other}"), Category::Other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_ds1_animations() {
        let anim = Animation {
            id: 3000,
            events: vec![],
        };
        assert_eq!(anim.name(Flavor::Ds1), "a00_3000");
        let anim = Animation {
            id: 23000,
            events: vec![],
        };
        assert_eq!(anim.name(Flavor::Ds1), "a02_3000");
    }

    #[test]
    fn classifies_invincibility() {
        let event = Event {
            kind: 0,
            start: 0.1,
            end: 0.4,
            params: 8i32.to_le_bytes().to_vec(),
        };
        assert_eq!(ds1_event(&event).1, Category::Invincible);
    }
}
