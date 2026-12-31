//! What is kept of an attempt, besides [`crate::movement`].
use crate::{Ticks, attempt::FailsOn, attempt::Noted, contact::Contact, rules::Rule};

/// Whether a fight counts as an attempt at the boss.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Attempt,
    /// Never fails, and stays out of success rates and best times.
    Practice,
}

/// The rules someone plays under. All statistics come from one category.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Category {
    pub id: i64,
    /// The same on every machine.
    pub key: String,
    pub name: String,
    pub fails_on: FailsOn,
    /// What the player may not do. Breaking one is marked and never fails an
    /// attempt.
    pub rules: Vec<Rule>,
}

/// What is known when an attempt begins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    /// Route ID of the game.
    pub game: String,
    /// The same on every machine, see the recorder of the game.
    pub boss: String,
    pub boss_name: String,
    pub category: i64,
    pub mode: Mode,
    /// Unix time in milliseconds.
    pub began_at: i64,
    pub game_version: String,
    /// Who fought. Older recordings don't say.
    pub player: Option<Player>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Player {
    pub name: String,
    /// The character's play time when it began, in milliseconds.
    pub play_time: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Player,
    Boss,
    /// Anyone else, such as an enemy the player locked on to.
    Other,
    Projectile,
}

/// A character or projectile. When the same number appears again, that one
/// replaces it: someone turned out to be a boss.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thing {
    pub number: u32,
    pub kind: Kind,
    /// The character model, or the projectile's ID.
    pub model: u32,
    /// The NPC parameter, 0 for the player and projectiles.
    pub param: u32,
    /// Who shot a projectile.
    pub owner: Option<u32>,
}

/// A value that is noted when it changes. Until it is noted it is 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, strum::FromRepr)]
#[repr(u8)]
pub enum Value {
    Hp = 1,
    MaxHp = 2,
    /// 0 when nothing is grabbed, else the game's state of the grab.
    Grab = 3,
    /// `detail` is the kind of buildup; the value counts down to the proc. Its
    /// maximum has 100 added to the detail.
    Buildup = 4,
    /// `detail` is the effect; 1 while it is on.
    Effect = 5,
    PoiseBroken = 6,
    /// The game's bits of what someone wants to do.
    Requests = 7,
    /// The game's bits of what waits behind another move.
    Queued = 8,
    /// `detail` is the slot as the game numbers it, the value the item.
    Equipment = 9,
    /// The number of who the player locked on to, or -1 for someone who doesn't
    /// take part.
    LockedOn = 10,
    Riding = 11,
    /// `detail` is a [`Tool`]; 0 while it is off.
    Tool = 12,
    /// 0 once a projectile is gone or a character is unloaded.
    Exists = 13,
    /// `detail` is a [`Setup`].
    Setup = 14,
    Guard = 15,
    /// The game's bits of what someone's animation does right now, such as
    /// dodging and invincible.
    Actions = 16,
    /// These are only looked at every [`crate::recorder::OFTEN`], and are also
    /// in the movement of every frame, which can be deleted.
    Stamina = 17,
    /// To the player, in centimetres.
    Distance = 18,
    /// Where the player is, in thousandths of radians from where they face.
    /// Positive is to their right.
    Angle = 19,
    /// What is left until a stance break, in hundredths.
    Stance = 20,
    /// What keeps them from being interrupted, in hundredths.
    Poise = 21,
}

/// Practice tools that change what a fight says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Tool {
    NoDeath = 1,
    NoDamage = 2,
    NoHit = 3,
    OneShot = 4,
    InfiniteStamina = 5,
    InfiniteFp = 6,
    InfiniteConsumables = 7,
    /// Enemies don't see or hear the player.
    Unnoticed = 8,
    NoAttack = 9,
    NoMove = 10,
    NoAi = 11,
    /// The act that the boss is made to pick.
    ForcedAct = 12,
    NoStagger = 13,
    InfinitePoise = 14,
    /// Thousandths of the normal speed, 0 when it is normal.
    GameSpeed = 15,
    AnimationSpeed = 16,
}

/// What a character is like when a fight begins, or later when it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Setup {
    Level = 1,
    Vigor = 2,
    Mind = 3,
    Endurance = 4,
    Strength = 5,
    Dexterity = 6,
    Intelligence = 7,
    Faith = 8,
    Arcane = 9,
    ScadutreeBlessing = 10,
    SpiritAshBlessing = 11,
    /// How often the game was beaten, so 1 is NG+.
    Cycle = 12,
    GreatRune = 13,
    /// How many of the flasks are for HP, not how many of those are left.
    HpFlasks = 14,
    FpFlasks = 15,
    /// 1 one-handed, 2 left weapon and 3 right weapon in both hands.
    Grip = 16,
    /// Which of the three weapons is in that hand.
    LeftWeapon = 17,
    RightWeapon = 18,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Mark(crate::attempt::Mark),
    Thing(Thing),
    /// An animation began, also when it is the same one again.
    Animation {
        thing: u32,
        id: i32,
        /// Seconds into it when it was seen first.
        from: f32,
        /// Seconds, when nothing cuts it short.
        length: f32,
        /// It plays over another animation that goes on, such as a flinch over
        /// an attack.
        over: bool,
    },
    Contact(Contact),
    /// The boss picked an act, which can be the same one again.
    Act {
        thing: u32,
        act: u8,
        /// Between the player and the boss, in metres.
        distance: f32,
        /// Where the player was, in radians from where the boss faced. Positive
        /// is to its right.
        angle: f32,
        /// What the boss's AI remembered, as the game keeps it.
        memory: Vec<u8>,
    },
    Changed {
        thing: u32,
        value: Value,
        detail: i64,
        now: i64,
    },
    /// Hits or frames that happened but weren't read.
    Missed {
        hits: u32,
        frames: u32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Timed {
    pub at: Ticks,
    pub event: Event,
}

impl From<Noted> for Timed {
    fn from(noted: Noted) -> Self {
        Self {
            at: noted.at,
            event: Event::Mark(noted.mark),
        }
    }
}

/// The marks and contacts [`crate::attempt::judge`] works from.
pub fn for_judging(events: &[Timed]) -> (Vec<Noted>, Vec<(Ticks, Contact)>) {
    let mut marks = Vec::new();
    let mut contacts = Vec::new();
    for Timed { at, event } in events {
        match event {
            Event::Mark(mark) => marks.push(Noted {
                at: *at,
                mark: *mark,
            }),
            Event::Contact(contact) => contacts.push((*at, contact.clone())),
            _ => {}
        }
    }
    (marks, contacts)
}
