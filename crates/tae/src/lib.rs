//! TAE ("TimeAct") files: per-animation event timelines. Events mark hitbox
//! windows, invincibility, cancels, sounds and effects, which is what the
//! inspector draws as an attack timeline.
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use smallvec::SmallVec;
use std::collections::{HashMap, HashSet};
use veyveytool_formats::budget::Budget;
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

/// The kind of the event that lets a character turn its body towards its target, on top
/// of the animation.
pub const TURN: i32 = 700;
/// The kind of the event that makes the way of an animation longer or shorter, so that it
/// ends near the target.
pub const LUNGE: i32 = 760;

#[derive(Clone, Debug, Serialize)]
pub struct Event {
    pub kind: i32,
    /// Seconds from the start of the animation.
    pub start: f32,
    pub end: f32,
    /// The first parameter bytes: enough for flag types and attack ids, and all of the
    /// events that let a character [turn](TURN) or [lunge](LUNGE).
    pub params: SmallVec<[u8; 16]>,
    /// Its place among the events in the file. When two of a kind overlap that set the same
    /// thing, the game goes by the later one.
    pub place: u16,
}

impl Event {
    pub fn param_i32(&self, index: usize) -> Option<i32> {
        let at = index * 4;
        self.params
            .get(at..at + 4)
            .map(|b| i32::from_le_bytes(b.try_into().expect("4 bytes")))
    }

    pub fn param_f32(&self, index: usize) -> Option<f32> {
        Some(f32::from_bits(self.param_i32(index)? as u32))
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Animation {
    pub id: u64,
    /// The animation whose motion file it plays: often its own, but many
    /// attacks borrow another's and only have their own events.
    pub motion: u64,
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
        let mut total = 0.0f32;
        let mut key = 0.0f32;
        for e in &self.events {
            let t = if e.end > 1000.0 { e.start } else { e.end };
            total = total.max(t);
            if !matches!(
                category(e, flavor),
                Category::Movement | Category::Other | Category::Effect | Category::Sound
            ) {
                key = key.max(t);
            }
        }
        if key > 0.0 {
            (key + 0.5).min(total.max(key))
        } else {
            total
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

impl Tae {
    /// Take the animations only `base` has, as the game does for a variant of
    /// a model.
    pub fn fill_from(&mut self, base: Self) {
        let own: HashSet<u64> = self.animations.iter().map(|a| a.id).collect();
        let missing = base.animations.into_iter();
        self.animations
            .extend(missing.filter(|a| !own.contains(&a.id)));
        self.animations.sort_by_key(|animation| animation.id);
    }

    /// Give the plain numbers no animation has to the first set of `size`
    /// numbers that has one.
    pub fn fill_from_sets(&mut self, size: u64) {
        let mut known: HashSet<u64> = self.animations.iter().map(|a| a.id).collect();
        let mut found = Vec::new();
        for animation in &self.animations {
            if known.insert(animation.id % size) {
                found.push(Animation {
                    id: animation.id % size,
                    ..animation.clone()
                });
            }
        }
        self.animations.extend(found);
        self.animations.sort_by_key(|animation| animation.id);
    }

    /// Use the animation set of an enemy that shares its files with others:
    /// every animation is played with `offset` added to its number, or as it
    /// is when there is no such animation.
    pub fn shift(&mut self, offset: u64) {
        let shifted: Vec<Animation> = (self.animations.iter())
            .filter_map(|animation| {
                let id = animation.id.checked_sub(offset).filter(|id| *id < offset)?;
                Some(Animation {
                    id,
                    ..animation.clone()
                })
            })
            .collect();
        for animation in shifted {
            match self.animations.iter_mut().find(|a| a.id == animation.id) {
                Some(shared) => *shared = animation,
                None => self.animations.push(animation),
            }
        }
        self.animations.sort_by_key(|animation| animation.id);
    }
}

/// More than any game has in one file, whose animations may share events.
const MAX_EVENTS: usize = 1 << 20;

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
    let table_at = if wide {
        r.u64_at(0x58)?
    } else {
        u64::from(r.u32_at(0x58)?)
    } as usize;
    let size = if wide { 8 } else { 4 };
    let count = r.table(table_at, count as usize, size * 2)?;
    r.seek(table_at)?;
    let mut animations = Vec::with_capacity(count);
    let budget = Budget::new(MAX_EVENTS);
    // Animations that are another one altogether, events and all.
    let mut copies = Vec::new();
    for _ in 0..count {
        let anim_id = r.varint(wide)?;
        let offset = r.varint(wide)? as usize;
        let events = read_events(&r, &budget, offset, flavor, wide, size)
            .with_context(|| format!("animation {anim_id}"))?;
        let borrowed = read_borrowed(&r, offset, wide, size);
        if events.is_empty()
            && let Some(Borrowed::All(from)) = borrowed
        {
            copies.push((animations.len(), from));
        }
        animations.push(Animation {
            id: anim_id,
            motion: match borrowed {
                Some(Borrowed::All(from) | Borrowed::Motion(from)) => from,
                None => anim_id,
            },
            events,
        });
    }
    let position: HashMap<u64, usize> = (animations.iter().enumerate())
        .map(|(index, animation)| (animation.id, index))
        .collect();
    for (index, from) in copies {
        if let Some(from) = position.get(&from) {
            animations[index].events = animations[*from].events.clone();
        }
    }
    let direct: Vec<u64> = animations.iter().map(|a| a.motion).collect();
    for animation in &mut animations {
        // What it borrows from may borrow as well. Two that borrow from each
        // other have no motion.
        for _ in 0..8 {
            let Some(from) = position.get(&animation.motion) else {
                break;
            };
            animation.motion = direct[*from];
        }
    }
    Ok(Tae {
        id,
        flavor,
        animations,
    })
}

/// What an animation takes from another.
enum Borrowed {
    Motion(u64),
    All(u64),
}

/// The part before the name of its source file. Broken ones borrow nothing:
/// only the picture of that attack depends on it.
fn read_borrowed(r: &Reader, offset: usize, wide: bool, size: usize) -> Option<Borrowed> {
    let varint = |at: usize| {
        let mut r = r.clone();
        r.seek(at).ok()?;
        r.varint(wide).ok()
    };
    // In both layouts it's 24 bytes in, after other counts and offsets.
    let header = varint(offset + 24)? as usize;
    let fields = varint(header + size)? as usize + size;
    let borrowed = |at: usize| u64::try_from(r.i32_at(at).ok()?).ok().filter(|id| *id > 0);
    match varint(header)? {
        // Loops, borrows, loads late, padding, then what it borrows from.
        0 if r.slice(fields + 1, 1).ok()? == [1] => borrowed(fields + 4).map(Borrowed::Motion),
        1 => borrowed(fields).map(Borrowed::All),
        _ => None,
    }
}

fn read_events(
    r: &Reader,
    budget: &Budget,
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
    let headers = headers as usize;
    let count = r.table(headers, count as usize, size * 3)?;
    budget.take(count)?;
    let mut h = r.clone();
    h.seek(headers)?;
    let mut events = Vec::with_capacity(count);
    for place in 0..count {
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
            SmallVec::new()
        } else {
            let len = match kind {
                TURN => 40,
                LUNGE => 24,
                _ => 16,
            };
            let len = len.min(r.len().saturating_sub(params_at));
            SmallVec::from_slice(r.slice(params_at, len)?)
        };
        events.push(Event {
            kind,
            start,
            end,
            params,
            place: place as u16,
        });
    }
    if !events.is_sorted_by(|a, b| a.start.total_cmp(&b.start).is_le()) {
        events.sort_unstable_by(|a, b| a.start.total_cmp(&b.start));
    }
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

/// Zero-allocation classifier for an event; always matches `describe(event, flavor).1`.
#[inline]
pub fn category(event: &Event, flavor: Flavor) -> Category {
    if flavor == Flavor::Ds2 {
        return match event.kind {
            2200 => Category::Hitbox,
            2202 | 2300 => Category::Projectile,
            280100 => Category::Movement,
            _ => Category::Other,
        };
    }
    if flavor != Flavor::Ds1 {
        match event.kind {
            131 | 132 | 237 => return Category::Sound,
            795 => return Category::SuperArmor,
            700 | 703 | 705 | 707 | 760 => return Category::Movement,
            601 => return Category::Other,
            _ => {}
        }
    }
    match event.kind {
        0 => match event.param_i32(0).unwrap_or(-1) {
            8 | 67 | 68 | 94 => Category::Invincible,
            24 | 45 => Category::SuperArmor,
            5 | 63 | 73 => Category::Parry,
            7 | 27 => Category::Movement,
            23 | 41 | 78 | 79 | 86 | 11 | 4 | 16 | 17 | 26 | 29 | 32 => Category::Cancel,
            _ => Category::Other,
        },
        1 | 5 | 304 => Category::Hitbox,
        2 => Category::Projectile,
        24 => Category::Cancel,
        66 | 67 | 96..=121 | 144 | 145 | 302 | 401 => Category::Effect,
        128..=130 => Category::Sound,
        224 | 236 => Category::Movement,
        305 => Category::SuperArmor,
        _ => Category::Other,
    }
}

/// Whether a hitbox event grabs you instead of hitting.
pub fn is_grab(event: &Event, flavor: Flavor) -> bool {
    flavor != Flavor::Ds2 && event.kind == 304
}

/// Whether an event gives hyper armor, as opposed to ending or scaling it.
pub fn is_hyper_armor(event: &Event, flavor: Flavor) -> bool {
    match event.kind {
        0 => flavor != Flavor::Ds2 && event.param_i32(0) == Some(24),
        795 => !matches!(flavor, Flavor::Ds1 | Flavor::Ds2),
        _ => false,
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
            // Every breath and fireball checked leaves on it.
            2300 => ("Shot (unconfirmed)".into(), Category::Projectile),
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

    /// A file whose `animations` all have the one list of `events`.
    fn sharing(animations: u32, events: u32) -> Vec<u8> {
        let mut file = vec![0; 0x60];
        let put = |file: &mut Vec<u8>, at: usize, value: u32| {
            file[at..at + 4].copy_from_slice(&value.to_le_bytes());
        };
        file[..4].copy_from_slice(b"TAE ");
        put(&mut file, 8, 0x1000B);
        put(&mut file, 0x54, animations);
        put(&mut file, 0x58, 0x60);
        let list = 0x60 + animations * 8;
        for _ in 0..animations {
            file.extend([0, list].map(u32::to_le_bytes).concat());
        }
        let headers = list + 8;
        file.extend([events, headers].map(u32::to_le_bytes).concat());
        let zeros = headers + events * 12;
        for _ in 0..events {
            file.extend([zeros; 3].map(u32::to_le_bytes).concat());
        }
        file.extend([0; 12]);
        file
    }

    #[test]
    fn animations_can_share_events_but_not_without_end() {
        let tae = parse(&sharing(3, 2)).unwrap();
        assert_eq!(tae.animations.len(), 3);
        assert!(tae.animations.iter().all(|a| a.events.len() == 2));
        assert!(parse(&sharing(2_000, 9_000)).is_err());
    }

    #[test]
    fn names_ds1_animations() {
        let anim = Animation {
            id: 3000,
            motion: 3000,
            events: vec![],
        };
        assert_eq!(anim.name(Flavor::Ds1), "a00_3000");
        let anim = Animation {
            id: 23000,
            motion: 23000,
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
            params: SmallVec::from_slice(&8i32.to_le_bytes()),
            place: 0,
        };
        assert_eq!(ds1_event(&event).1, Category::Invincible);
        assert_eq!(category(&event, Flavor::Ds1), Category::Invincible);
    }

    #[test]
    fn grabs_and_hyper_armor_are_told_from_their_likes() {
        let event = |kind, param: i32| Event {
            kind,
            start: 0.,
            end: 1.,
            params: SmallVec::from_slice(&param.to_le_bytes()),
            place: 0,
        };
        assert!(is_grab(&event(304, 0), Flavor::Ds3));
        assert!(!is_grab(&event(1, 0), Flavor::Ds3));
        assert!(!is_grab(&event(304, 0), Flavor::Ds2));
        assert!(is_hyper_armor(&event(0, 24), Flavor::Ds1));
        assert!(!is_hyper_armor(&event(0, 45), Flavor::Ds1));
        assert!(!is_hyper_armor(&event(305, 0), Flavor::Sekiro));
    }

    #[test]
    fn category_matches_describe_for_all_flavors_kinds_and_flags() {
        let flavors = [Flavor::Ds1, Flavor::Ds2, Flavor::Ds3, Flavor::Sekiro];
        let kinds = [
            -1, 0, 1, 2, 5, 16, 24, 66, 67, 95, 96, 110, 121, 122, 128, 129, 130, 131, 132, 144,
            145, 224, 226, 236, 237, 302, 303, 304, 305, 401, 601, 700, 703, 705, 707, 760, 795,
            2200, 2202, 280100, 99999,
        ];
        for flavor in flavors {
            for &kind in &kinds {
                if kind == 0 {
                    for flag in -1i32..=110 {
                        let event = Event {
                            kind,
                            start: 0.0,
                            end: 1.0,
                            params: SmallVec::from_slice(&flag.to_le_bytes()),
                            place: 0,
                        };
                        assert_eq!(
                            category(&event, flavor),
                            describe(&event, flavor).1,
                            "mismatch for {flavor:?} kind=0 flag={flag}"
                        );
                    }
                    // Also check empty params (unwrap_or(-1))
                    let empty = Event {
                        kind: 0,
                        start: 0.0,
                        end: 1.0,
                        params: SmallVec::new(),
                        place: 0,
                    };
                    assert_eq!(category(&empty, flavor), describe(&empty, flavor).1);
                } else {
                    let event = Event {
                        kind,
                        start: 0.0,
                        end: 1.0,
                        params: SmallVec::from_slice(&[1, 0, 0, 0, 2, 0, 0, 0]),
                        place: 0,
                    };
                    assert_eq!(
                        category(&event, flavor),
                        describe(&event, flavor).1,
                        "mismatch for {flavor:?} kind={kind}"
                    );
                }
            }
        }
    }

    #[test]
    fn parses_synthetic_ds1_and_ds3_tae_binaries() {
        // Synthetic DS1 (32-bit, version 0x1000B) with 1 animation and 2 unsorted events.
        let mut buf = vec![0u8; 0x200];
        buf[0..4].copy_from_slice(b"TAE ");
        buf[4] = 0; // little-endian
        buf[7] = 0; // 32-bit offsets
        buf[8..12].copy_from_slice(&0x1000Bi32.to_le_bytes());
        buf[0x50..0x54].copy_from_slice(&2240i32.to_le_bytes()); // tae id
        buf[0x54..0x58].copy_from_slice(&1i32.to_le_bytes()); // 1 animation
        buf[0x58..0x5C].copy_from_slice(&0x80u32.to_le_bytes()); // anim table at 0x80

        // Anim entry at 0x80: id=3000, anim_data_offset=0x90
        buf[0x80..0x84].copy_from_slice(&3000u32.to_le_bytes());
        buf[0x84..0x88].copy_from_slice(&0x90u32.to_le_bytes());

        // Anim data at 0x90 (DS1): event_count=2, event_headers_offset=0xA0
        buf[0x90..0x94].copy_from_slice(&2i32.to_le_bytes());
        buf[0x94..0x98].copy_from_slice(&0xA0u32.to_le_bytes());

        // Event headers at 0xA0 (each 3*4 = 12 bytes), deliberately unsorted by start time.
        // Event 0: start=0.8 (at 0x100), end=1.2 (at 0x104), data=0x120 (kind=128 Sound)
        buf[0xA0..0xA4].copy_from_slice(&0x100u32.to_le_bytes());
        buf[0xA4..0xA8].copy_from_slice(&0x104u32.to_le_bytes());
        buf[0xA8..0xAC].copy_from_slice(&0x120u32.to_le_bytes());
        // Event 1: start=0.2 (at 0x108), end=0.5 (at 0x10C), data=0x130 (kind=1 Attack, params at 0x150)
        buf[0xAC..0xB0].copy_from_slice(&0x108u32.to_le_bytes());
        buf[0xB0..0xB4].copy_from_slice(&0x10Cu32.to_le_bytes());
        buf[0xB4..0xB8].copy_from_slice(&0x130u32.to_le_bytes());

        // Times
        buf[0x100..0x104].copy_from_slice(&0.8f32.to_le_bytes());
        buf[0x104..0x108].copy_from_slice(&1.2f32.to_le_bytes());
        buf[0x108..0x10C].copy_from_slice(&0.2f32.to_le_bytes());
        buf[0x10C..0x110].copy_from_slice(&0.5f32.to_le_bytes());

        // Event 0 data at 0x120: kind=128, params_at=0
        buf[0x120..0x124].copy_from_slice(&128i32.to_le_bytes());
        buf[0x124..0x128].copy_from_slice(&0u32.to_le_bytes());
        // Event 1 data at 0x130: kind=1, params_at=0x150
        buf[0x130..0x134].copy_from_slice(&1i32.to_le_bytes());
        buf[0x134..0x138].copy_from_slice(&0x150u32.to_le_bytes());
        // Params at 0x150: attack #42 at index 1
        buf[0x150..0x154].copy_from_slice(&0i32.to_le_bytes());
        buf[0x154..0x158].copy_from_slice(&42i32.to_le_bytes());

        let tae = parse(&buf).unwrap();
        assert_eq!(tae.id, 2240);
        assert_eq!(tae.flavor, Flavor::Ds1);
        assert_eq!(tae.animations.len(), 1);
        let anim = &tae.animations[0];
        assert_eq!((anim.id, anim.motion), (3000, 3000));
        assert_eq!(anim.events.len(), 2);
        // Sorted by start time: attack (0.2..0.5) before sound (0.8..1.2).
        assert_eq!(anim.events[0].kind, 1);
        assert_eq!(anim.events[0].param_i32(1), Some(42));
        assert_eq!(category(&anim.events[0], tae.flavor), Category::Hitbox);
        assert_eq!(anim.events[1].kind, 128);
        assert!(anim.events[1].params.is_empty());
        assert_eq!(category(&anim.events[1], tae.flavor), Category::Sound);
        // active_length: key = 0.5 -> (0.5 + 0.5).min(1.2) = 1.0
        assert!((anim.active_length(tae.flavor) - 1.0).abs() < 1e-6);

        // Synthetic 64-bit Sekiro/ER TAE (0x1000D) with 1 animation & 1 event.
        let mut buf64 = vec![0u8; 0x300];
        buf64[0..4].copy_from_slice(b"TAE ");
        buf64[4] = 0; // little-endian
        buf64[7] = 0xFF; // 64-bit
        buf64[8..12].copy_from_slice(&0x1000Di32.to_le_bytes());
        buf64[0x50..0x54].copy_from_slice(&4700i32.to_le_bytes());
        buf64[0x54..0x58].copy_from_slice(&1i32.to_le_bytes());
        buf64[0x58..0x60].copy_from_slice(&0x80u64.to_le_bytes());

        // Anim entry at 0x80: id=3000000, offset=0xA0
        buf64[0x80..0x88].copy_from_slice(&3_000_000u64.to_le_bytes());
        buf64[0x88..0x90].copy_from_slice(&0xA0u64.to_le_bytes());

        // Anim data at 0xA0 (64-bit): headers=0x100, skip 24 bytes, count=1 at 0xC0
        buf64[0xA0..0xA8].copy_from_slice(&0x100u64.to_le_bytes());
        buf64[0xC0..0xC4].copy_from_slice(&1i32.to_le_bytes());

        // Event header at 0x100: start_at=0x140, end_at=0x144, data_at=0x160
        buf64[0x100..0x108].copy_from_slice(&0x140u64.to_le_bytes());
        buf64[0x108..0x110].copy_from_slice(&0x144u64.to_le_bytes());
        buf64[0x110..0x118].copy_from_slice(&0x160u64.to_le_bytes());

        buf64[0x140..0x144].copy_from_slice(&0.1f32.to_le_bytes());
        buf64[0x144..0x148].copy_from_slice(&0.6f32.to_le_bytes());
        buf64[0x160..0x164].copy_from_slice(&795i32.to_le_bytes()); // Poise / hyper armor
        buf64[0x168..0x170].copy_from_slice(&0u64.to_le_bytes());

        // It borrows its motion: header at 0x180, fields at 0x190.
        buf64[0xB8..0xC0].copy_from_slice(&0x180u64.to_le_bytes());
        buf64[0x188..0x190].copy_from_slice(&0x190u64.to_le_bytes());
        buf64[0x199] = 1;
        buf64[0x19C..0x1A0].copy_from_slice(&2_003_014i32.to_le_bytes());

        let tae64 = parse(&buf64).unwrap();
        assert_eq!(tae64.animations[0].motion, 2_003_014);
        assert_eq!(tae64.flavor, Flavor::Sekiro);
        assert_eq!(tae64.animations[0].name(tae64.flavor), "a003_000000");
        assert_eq!(
            category(&tae64.animations[0].events[0], tae64.flavor),
            Category::SuperArmor
        );
    }

    #[test]
    fn a_variant_only_takes_what_it_lacks() {
        let tae = |animations: &[(u64, u64)]| Tae {
            id: 0,
            flavor: Flavor::Ds3,
            animations: (animations.iter())
                .map(|&(id, motion)| Animation {
                    id,
                    motion,
                    events: Vec::new(),
                })
                .collect(),
        };
        let mut variant = tae(&[(20, 20), (3001, 3001)]);
        variant.fill_from(tae(&[(3000, 3000), (3001, 3005)]));
        let motions: Vec<_> = variant
            .animations
            .iter()
            .map(|a| (a.id, a.motion))
            .collect();
        assert_eq!(motions, [(20, 20), (3000, 3000), (3001, 3001)]);
    }

    #[test]
    fn a_shifted_set_replaces_only_what_it_has() {
        let animation = |id, motion| Animation {
            id,
            motion,
            events: Vec::new(),
        };
        let mut tae = Tae {
            id: 0,
            flavor: Flavor::Sekiro,
            animations: vec![
                animation(3000, 3000),
                animation(3001, 3001),
                animation(1_003_001, 3009),
                animation(1_003_002, 1_003_002),
                animation(2_003_000, 2_003_000),
            ],
        };
        tae.shift(1_000_000);
        let motions: Vec<_> = (tae.animations.iter())
            .map(|animation| (animation.id, animation.motion))
            .collect();
        assert_eq!(
            motions,
            [
                (3000, 3000),
                (3001, 3009),
                (3002, 1_003_002),
                (1_003_001, 3009),
                (1_003_002, 1_003_002),
                (2_003_000, 2_003_000),
            ]
        );
    }
}
