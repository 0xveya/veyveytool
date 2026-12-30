//! What a recorder of boss fights reads, once per frame of the game.
//!
//! Everything is read as it is right now, because a recorder runs beside whatever
//! else uses the game, also while it loads. Only the place of the event flags
//! comes from the pointer cache, since it stays the same.
use {
    crate::{
        event,
        offsets::{
            chr_dbg_flags::ChrDbgOffset,
            chr_ins::{
                self, CHR_BEHAVIOR_MODULE, CHR_DATA_MODULE, CHR_PHYSICS_MODULE, CHR_RESIST_MODULE,
                CHR_RIDE_MODULE, CHR_SUPER_ARMOR_MODULE, CHR_TIME_ACT_MODULE, ai_think_offsets,
                behavior_offsets, bit_flags, com_manipulator, data_flags, data_offsets,
                debug_flags, physics_offsets, ride_offsets,
            },
            code_cave::CaveAddr,
            cs_flipper_imp, game_data_man, lock_tgt_man_imp,
            module_offsets::{BasePointer, Data},
            world_chr_man,
        },
        resources::{
            bosses::{BOSSES, Boss},
            chr_names::CHR_NAMES,
        },
    },
    std::collections::BTreeMap,
    veyveytool_memory::{
        address::{Address, holds_object},
        attached,
        sys::{
            read, read_bytes,
            sys_error::{SysError, SysResult},
        },
    },
};

/// `CSFeMan`, which draws the boss health bars. Not in `versions.tsv`, because
/// it is only known for the version that fights can be recorded in.
const FE_MAN: u64 = 0x3d72910;
const BARS: u64 = 0x5bf0;
/// `CSBulletManager`
const BULLET_MAN: u64 = 0x3d697c8;
/// In `WorldChrMan`: where the list of characters by distance begins and ends.
const BY_DISTANCE: u64 = 0x1f1e8;
/// In the flipper, on the game's 10 MHz clock.
const FRAME_ENDED: u64 = 0x58;
/// In `GameDataMan`.
const FIGHTING: u64 = 0xc0;
/// The entity ID of who has the boss health bar.
const BAR_ENTITY: u64 = 0xc8;
const CLEAR_COUNT: u64 = 0x120;
/// In a `PlayerIns`: the handle of who it locked on to.
const LOCKED_ON: u64 = 0x6b0;
/// In `PlayerGameData`: how weapons are held, then the slot of each hand, and
/// the IDs of everything worn.
const GRIP: u64 = 0x324;
const EQUIPMENT: u64 = 0x398;
/// On while the time of day stands still, as it does during cutscenes and while
/// loading. It can also stand still all the time, such as for a character who was
/// just in the Cave of Knowledge.
const CUTSCENE_FLAG: u32 = 2200;

/// More than ever exist at once. A list the game is just changing can lead
/// around in circles.
const MOST_CHARACTERS: u64 = 1024;
const MOST_PROJECTILES: usize = 128;
const MOST_EFFECTS: usize = 128;

/// How many slots [`Player::equipment`] has: six weapons, four kinds of ammo,
/// armor and talismans, with unused ones between.
pub const EQUIPMENT_SLOTS: usize = 22;

/// In what controls a character: the character itself, and its AI. Players have
/// something else at the place of the pointer to it.
const CONTROLLED: u64 = 0xa8;
const AI: u64 = 0xc0;
/// The parts of an AI's memory that decide its next act: its numbers, timers
/// and cooldowns, and what it noticed last.
const AI_MEMORY: [(u64, usize); 3] = [(0x6c0, 0x8910), (0xc3e0, 0xc0), (0xd980, 0x1050)];
/// The numbers that an AI's script keeps by name, in the order in which it first
/// used them: the hash of the name, the number, and the name in UTF-16.
const NAMED: u64 = 0x7cc;
const NAMED_SIZE: usize = 0x88;
const MOST_NAMED: usize = 256;
/// How many of them there are.
const NAMED_COUNT: u64 = 0x8fcc;
/// The numbers that it keeps by their place.
const NUMBERS: u64 = 0x6cc;
const MOST_NUMBERS: u64 = 16;
/// The one that newer scripts draw at random whenever they pick an act.
const DRAWN: &str = "BackLife_AAA";

fn field<T: bytemuck::AnyBitPattern>(bytes: &[u8], at: usize) -> T {
    bytemuck::pod_read_unaligned(&bytes[at..at + size_of::<T>()])
}

fn pointer(at: u64) -> SysResult<u64> {
    read::<u64>(at)
}

fn base(pointer_at: impl Address) -> SysResult<u64> {
    pointer(pointer_at.u64_address())
}

/// Whether fights can be recorded in this version of the game.
pub fn supported() -> bool {
    crate::damage::supported()
}

/// When the game last finished a frame. It changes once per frame.
pub fn frame_ended() -> SysResult<u64> {
    read(base(BasePointer::CsFlipperImp)? + FRAME_ENDED)
}

/// Whether the game says that a boss fight is going on.
pub fn is_fighting() -> SysResult<bool> {
    Ok(read::<u8>(base(BasePointer::GameDataMan)? + FIGHTING)? != 0)
}

/// Can also be true all the time, see [`CUTSCENE_FLAG`].
pub fn in_cutscene() -> SysResult<bool> {
    event::get_event(CUTSCENE_FLAG)
}

/// Where the player's character is, `None` while there is none.
pub fn player() -> SysResult<Option<u64>> {
    let at = base(BasePointer::WorldChrMan)? + world_chr_man::player_ins() as u64;
    if holds_object(BasePointer::WorldChrMan, world_chr_man::player_ins())? {
        Ok(Some(pointer(at)?))
    } else {
        Ok(None)
    }
}

/// A boss health bar on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    /// The text ID of the name on it.
    pub name: i32,
    pub handle: u64,
}

pub fn bars() -> SysResult<Vec<Bar>> {
    let bytes = read::<[u8; 0x60]>(pointer(attached::module_base() + FE_MAN)? + BARS)?;
    Ok(bytes
        .as_chunks::<0x20>()
        .0
        .iter()
        .map(|bar| Bar {
            name: field(bar, 0),
            handle: field(bar, 8),
        })
        .filter(|bar| bar.handle != 0 && bar.handle != u64::MAX)
        .collect())
}

/// Where the character with this handle is, if it is loaded.
pub fn find(handle: u64) -> SysResult<Option<u64>> {
    let [begin, end] = read::<[u64; 2]>(base(BasePointer::WorldChrMan)? + BY_DISTANCE)?;
    let count = (end.saturating_sub(begin) / 16).min(MOST_CHARACTERS);
    let mut entries = vec![0; count as usize * 16];
    read_bytes(begin, &mut entries)?;
    Ok(entries
        .as_chunks::<16>()
        .0
        .iter()
        .map(|entry| field::<u64>(entry, 0))
        .find(|&at| is(at, handle)))
}

/// Whether the character with this handle is still at an address.
pub fn is(address: u64, handle: u64) -> bool {
    read::<u64>(address + chr_ins::HANDLE as u64).is_ok_and(|found| found == handle)
}

/// The model of a character, if that is still the one at the address.
pub fn model(address: u64, handle: u64) -> Option<u32> {
    is(address, handle)
        .then(|| read(address + chr_ins::CHR_ID as u64).ok())
        .flatten()
}

/// One animation in the last update of a character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playing {
    pub id: i32,
    /// Seconds into it before and after the update.
    pub from: f32,
    pub to: f32,
    pub length: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Character {
    pub handle: u64,
    pub npc_param: u32,
    pub model: u32,
    /// The map block that the position is relative to.
    pub block: u32,
    pub position: [f32; 3],
    /// Where it faces, in radians from +z towards +x.
    pub facing: f32,
    pub hp: i32,
    pub max_hp: i32,
    pub stamina: i32,
    pub cheats: Cheats,
    /// What keeps a character from being interrupted.
    pub poise: f32,
    /// What is left until a stance break.
    pub stance: f32,
    pub stance_broken: bool,
    /// All that the last update played, such as a flinch over an attack.
    pub animations: Vec<Playing>,
    /// Which animation updates that covers, to notice that some were missed:
    /// the next one starts where this one ended.
    pub updates: (u32, u32),
    /// The game's action flags, such as dodging and invincible.
    pub actions: u64,
    pub guard: u32,
    /// Poison, rot, bleed, death, frost, sleep and madness: what is left until
    /// each one procs, then the most of each.
    pub buildup: [i32; 14],
    pub grab: u32,
    pub riding: bool,
    pub requests: u64,
    pub queued: u64,
    pub effects: Vec<u32>,
    pub ai: Option<Ai>,
}

/// What practice tools set for one character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cheats {
    pub no_death: bool,
    pub no_damage: bool,
    pub no_hit: bool,
    pub no_attack: bool,
    pub no_move: bool,
    pub no_ai: bool,
    /// 1 is normal.
    pub speed: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ai {
    /// Where it is, for [`memory`].
    pub address: u64,
    pub act: u8,
    /// The act it is made to pick, or 0. For those of a sequence see
    /// [`forced_sequence`].
    pub forced: u8,
    /// Drawn at random whenever it picks an act, so it tells when it picks the
    /// same again. The scripts of some enemies don't have it.
    pub drawn: Option<u32>,
}

/// Reads a character. Fails when it isn't there, or not completely yet.
pub fn character(address: u64) -> SysResult<Character> {
    let head = read::<[u8; 0x198]>(address)?;
    let modules = read::<[u8; 0xf0]>(field::<u64>(&head, chr_ins::MODULES as usize))?;
    let module = |at: i32| field::<u64>(&modules, at as usize);

    let data = read::<[u8; 0x30]>(module(CHR_DATA_MODULE) + data_offsets::HEALTH as u64)?;
    let data = |at: i32| field::<i32>(&data, (at - data_offsets::HEALTH) as usize);
    let own = read::<u8>(module(CHR_DATA_MODULE) + data_flags() as u64)?;
    let flags = read::<u8>(address + debug_flags() as u64)?;
    let control = pointer(field::<u64>(&head, chr_ins::CHR_CTRL as usize) + 0xc8)?;
    let cheats = Cheats {
        no_death: own & bit_flags::NO_DEATH != 0,
        no_damage: own & bit_flags::NO_DAMAGE != 0,
        no_hit: flags & bit_flags::NO_HIT != 0,
        no_attack: flags & bit_flags::NO_ATTACK != 0,
        no_move: flags & bit_flags::NO_MOVE != 0,
        no_ai: read::<u8>(control + 0x24)? & bit_flags::DISABLE_AI != 0,
        speed: read(module(CHR_BEHAVIOR_MODULE) + behavior_offsets::ANIMATION_SPEED as u64)?,
    };

    let physics = read::<[u8; 0x30]>(module(CHR_PHYSICS_MODULE) + 0x50)?;
    let [x, y, z, w] = field::<[f32; 4]>(&physics, 0);
    // The rotation turns -z, not +z, to where a character faces.
    let facing = f32::atan2(-2. * (w * y + x * z), 2. * (x * x + y * y) - 1.);

    let time_act = read::<[u8; 0xa8]>(module(CHR_TIME_ACT_MODULE) + 0x20)?;
    let (written, first) = (field::<u32>(&time_act, 0xa0), field::<u32>(&time_act, 0xa4));
    let animations = if written < 10 && first < 10 {
        (0..(written + 10 - first) % 10)
            .map(|i| {
                let at = ((first + i) % 10 * 16) as usize;
                Playing {
                    id: field(&time_act, at),
                    from: field(&time_act, at + 4),
                    to: field(&time_act, at + 8),
                    length: field(&time_act, at + 12),
                }
            })
            .collect()
    } else {
        Vec::new()
    };

    let flags = read::<[u8; 0x30]>(module(0x8) + 0x18)?;
    let stance = read::<[u8; 0x18]>(module(CHR_SUPER_ARMOR_MODULE) + 0x10)?;
    let requests = read::<[u8; 0x30]>(module(0x80) + 0x10)?;
    let throw = pointer(module(0x88) + 0x10)?;
    let ride = pointer(module(CHR_RIDE_MODULE) + ride_offsets::NODE as u64)?;
    let handle = field(&head, chr_ins::HANDLE as usize);
    let character = Character {
        handle,
        npc_param: field(&head, 0x60),
        model: field(&head, chr_ins::CHR_ID as usize),
        block: field(&head, chr_ins::BLOCK_ID as usize),
        position: field(&physics, physics_offsets::COORDS as usize - 0x50),
        facing,
        hp: data(data_offsets::HEALTH),
        max_hp: data(data_offsets::MAX_HEALTH),
        stamina: data(data_offsets::SP),
        cheats,
        poise: read(module(0x48) + 0x10)?,
        stance: field(&stance, 0),
        stance_broken: stance[0x12] != 0,
        animations,
        updates: (first, written),
        actions: field(&flags, 0x28),
        guard: field(&flags, 0x8),
        buildup: read(module(CHR_RESIST_MODULE) + 0x10)?,
        grab: if throw == 0 { 0 } else { read(throw + 0x68)? },
        riding: ride != 0 && read::<i32>(ride + ride_offsets::IS_RIDING as u64)? != 0,
        requests: field(&requests, 0),
        queued: field(&requests, 0x28),
        effects: effects(field(&head, chr_ins::SPECIAL_EFFECT as usize))?,
        ai: ai_of(address)?.map(read_ai).transpose()?,
    };
    // Someone else can have come there meanwhile.
    match is(address, handle) {
        true => Ok(character),
        false => Err(SysError::NullPointer { pointer_type: None }),
    }
}

/// Where the AI of a character is, `None` for players.
fn ai_of(address: u64) -> SysResult<Option<u64>> {
    let control = pointer(address + com_manipulator() as u64)?;
    if control == 0 || pointer(control + CONTROLLED)? != address {
        return Ok(None);
    }
    Ok(Some(pointer(control + AI)?).filter(|&ai| ai != 0))
}

fn read_ai(address: u64) -> SysResult<Ai> {
    Ok(Ai {
        address,
        act: read(address + ai_think_offsets::last_act() as u64)?,
        forced: read(address + ai_think_offsets::force_act() as u64)?,
        drawn: named(address, DRAWN)?,
    })
}

/// The bits of a number that the AI's script keeps by `name`.
fn named(address: u64, name: &str) -> SysResult<Option<u32>> {
    let count = read::<u32>(address + NAMED_COUNT)? as usize;
    let mut table = vec![0; count.min(MOST_NAMED) * NAMED_SIZE];
    read_bytes(address + NAMED, &mut table)?;
    Ok(find_named(&table, name))
}

fn find_named(table: &[u8], name: &str) -> Option<u32> {
    let name: Vec<u8> = (name.encode_utf16().chain([0]))
        .flat_map(u16::to_le_bytes)
        .collect();
    let (entries, _) = table.as_chunks::<NAMED_SIZE>();
    (entries.iter())
        .find(|entry| entry[8..].starts_with(&name))
        .map(|entry| field(entry, 4))
}

/// How many acts a boss was already made to pick from a sequence, and the last of
/// them, see [`crate::target::ForceActSequence`].
pub fn forced_sequence() -> SysResult<(u32, u8)> {
    let (picked, acts) = (
        read::<u32>(CaveAddr::CurrentActIdx)?,
        read::<[u32; 10]>(CaveAddr::ActArray)?,
    );
    let last = picked
        .checked_sub(1)
        .and_then(|last| acts.get(last as usize));
    Ok((picked, last.map_or(0, |act| *act as u8)))
}

/// What the AI remembers, one part of [`AI_MEMORY`] after another.
pub fn memory(ai: &Ai) -> SysResult<Vec<u8>> {
    let mut memory = vec![0; AI_MEMORY.iter().map(|part| part.1).sum()];
    let mut rest = memory.as_mut_slice();
    for (at, len) in AI_MEMORY {
        let (part, after) = rest.split_at_mut(len);
        read_bytes(ai.address + at, part)?;
        rest = after;
    }
    Ok(memory)
}

/// What an AI's script keeps from one act to the next.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    pub numbers: BTreeMap<i64, f64>,
    pub named: BTreeMap<String, f64>,
}

/// What a script kept in this [`memory`].
pub fn kept(memory: &[u8]) -> Kept {
    let part = |at: u64, len: usize| {
        let from = usize::try_from(at - AI_MEMORY[0].0).ok()?;
        memory.get(from..from + len)
    };
    let number = |bytes: &[u8]| f64::from(field::<f32>(bytes, 0));
    let numbers = (0..MOST_NUMBERS)
        .filter_map(|place| Some((place as i64, number(part(NUMBERS + 4 * place, 4)?))));
    let count = part(NAMED_COUNT, 4).map_or(0, |bytes| field::<u32>(bytes, 0) as usize);
    let table = part(NAMED, count.min(MOST_NAMED) * NAMED_SIZE).unwrap_or_default();
    let named = table.as_chunks::<NAMED_SIZE>().0.iter().map(|entry| {
        let (letters, _) = entry[8..].as_chunks::<2>();
        let letters = letters.iter().map(|letter| u16::from_le_bytes(*letter));
        let name: Vec<u16> = letters.take_while(|letter| *letter != 0).collect();
        (String::from_utf16_lossy(&name), number(&entry[4..8]))
    });
    Kept {
        numbers: numbers.collect(),
        named: named.collect(),
    }
}

/// The IDs of the active effects, without repeats.
fn effects(list: u64) -> SysResult<Vec<u32>> {
    use crate::offsets::chr_ins::{SPEFFECT_ENTRY, speffect_offsets};
    let mut effects = Vec::new();
    if list == 0 {
        return Ok(effects);
    }
    let mut node = pointer(list + speffect_offsets::HEAD as u64)?;
    for _ in 0..MOST_EFFECTS {
        if node == 0 {
            break;
        }
        let entry = read::<[u8; 0x38]>(node)?;
        effects.push(field(&entry, SPEFFECT_ENTRY.id as usize));
        node = field(&entry, SPEFFECT_ENTRY.next as usize);
    }
    effects.sort_unstable();
    effects.dedup();
    Ok(effects)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projectile {
    pub handle: u64,
    /// In the game's projectile parameters.
    pub id: u32,
    /// The handle of who shot it.
    pub owner: u64,
    pub position: [f32; 3],
}

/// Everything that was shot, and whether that is all.
pub fn projectiles() -> SysResult<(Vec<Projectile>, bool)> {
    let mut found: Vec<Projectile> = Vec::new();
    let mut at = pointer(pointer(attached::module_base() + BULLET_MAN)? + 0x8)?;
    while at != 0 && found.len() < MOST_PROJECTILES {
        // One that is just going away ends the list for this frame.
        let (Ok(head), Ok(owner), Ok(id), Ok(next)) = (
            read::<[u8; 0x1c]>(at),
            read::<u64>(at + 0xb40),
            read::<u32>(at + 0xdd0),
            read::<u64>(at + 0xe18),
        ) else {
            break;
        };
        let handle = field(&head, 0x8);
        if found.iter().any(|known| known.handle == handle) {
            break;
        }
        found.push(Projectile {
            handle,
            id,
            owner,
            position: field(&head, 0x10),
        });
        at = next;
    }
    Ok((found, at == 0))
}

/// What only the player has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Player {
    /// Whom it locked on to.
    pub locked_on: Option<u64>,
    /// The ID of what is in each slot, with affinity and upgrade in a weapon's.
    pub equipment: [i32; EQUIPMENT_SLOTS],
    /// 1 one-handed, 2 left weapon and 3 right weapon in both hands.
    pub grip: u32,
    /// Which of the three weapons is in that hand, from 0.
    pub left: u32,
    pub right: u32,
    pub level: u32,
    /// Vigor, mind, endurance, strength, dexterity, intelligence, faith and
    /// arcane.
    pub attributes: [u32; 8],
    pub scadutree: u8,
    pub spirit_ash: u8,
    pub great_rune: bool,
    pub hp_flasks: u8,
    pub fp_flasks: u8,
    /// How often the game was beaten.
    pub cycle: u32,
}

pub fn player_only(address: u64) -> SysResult<Player> {
    use game_data_man::PlayerGameDataOffset as At;
    let data = base(BasePointer::GameDataMan)?;
    let own = pointer(data + game_data_man::PLAYER_GAME_DATA as u64)?;
    let stats = read::<[u8; 0x108]>(own)?;
    let [grip, left, right] = read::<[u32; 3]>(own + GRIP)?;
    let locked =
        read::<u8>(base(BasePointer::LockTgtManImp)? + lock_tgt_man_imp::IS_LOCKED as u64)? != 0;
    let handle = read::<u64>(address + LOCKED_ON)?;
    Ok(Player {
        locked_on: (locked && handle != 0 && handle != u64::MAX).then_some(handle),
        equipment: read(own + EQUIPMENT)?,
        grip,
        left,
        right,
        level: field(&stats, At::RuneLevel as usize),
        attributes: field(&stats, At::Vigor as usize),
        scadutree: stats[At::Scadutree as usize],
        spirit_ash: stats[At::SpiritAsh as usize],
        great_rune: stats[At::RuneArc as usize] != 0,
        hp_flasks: stats[0x101],
        fp_flasks: stats[0x102],
        cycle: read(data + CLEAR_COUNT)?,
    })
}

/// The game's own debug switches, and its speed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Switches {
    flags: [u8; 0x10],
    pub speed: f32,
}

impl Switches {
    pub fn read() -> SysResult<Self> {
        Ok(Self {
            flags: read(Data::ChrDbgFlags)?,
            speed: read(base(BasePointer::CsFlipperImp)? + cs_flipper_imp::game_speed() as u64)?,
        })
    }
    pub fn is(&self, switch: ChrDbgOffset) -> bool {
        self.flags[switch as usize] != 0
    }
}

/// What a boss is called on every machine, and where the game marks that it is
/// defeated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub key: String,
    pub name: String,
    pub defeat_flag: Option<u32>,
}

/// The entity ID of who has the boss health bar.
pub fn bar_entity() -> SysResult<u32> {
    read(base(BasePointer::GameDataMan)? + BAR_ENTITY)
}

/// Who is being fought right now, once a health bar shows it.
pub fn boss_here() -> SysResult<Option<Identity>> {
    if !is_fighting()? {
        return Ok(None);
    }
    let Some(bar) = bars()?.first().copied() else {
        return Ok(None);
    };
    let Some(boss) = find(bar.handle)? else {
        return Ok(None);
    };
    let boss = character(boss)?;
    Ok(Some(identify(boss.npc_param, boss.model, bar_entity()?)))
}

/// How far from where a fight is entered its boss can stand, in metres.
const ARENA: f32 = 120.;

/// Which boss someone with a health bar is. Several forms of one boss can have
/// parameters that the table doesn't have. Those are found by their entity ID,
/// which is numbered like the flag, or by where the player is.
pub fn identify(npc_param: u32, model: u32, entity: u32) -> Identity {
    let here = || -> SysResult<(u32, [f32; 3])> {
        let block = crate::player::player()?.block_id()?;
        Ok((block, crate::player::map_coords()?))
    };
    match find_boss(npc_param, entity, here().ok()) {
        Some(boss) => Identity {
            key: boss.flags[0].0.to_string(),
            name: boss.name.into(),
            defeat_flag: Some(boss.flags[0].0),
        },
        None => Identity {
            key: format!("npc-{npc_param}"),
            name: match CHR_NAMES.get(&(model as i32)) {
                Some(name) => (*name).into(),
                None => format!("c{model:04}"),
            },
            defeat_flag: None,
        },
    }
}

/// A boss that can be fought, whether or not that ever happened.
#[derive(Clone, Copy, Debug)]
pub struct Known {
    pub name: &'static str,
    /// Several bosses have the same name in different areas.
    pub area: &'static str,
    flag: u32,
    params: &'static [i32],
}

impl Known {
    /// The same as in [`Identity`].
    pub fn key(&self) -> String {
        self.flag.to_string()
    }

    /// The NPC parameters of its forms, as far as they are known.
    pub fn params(&self) -> impl Iterator<Item = u32> + use<> {
        self.params
            .iter()
            .filter_map(|param| u32::try_from(*param).ok())
    }
}

/// Every boss, in the order of the areas in the game.
pub fn bosses() -> impl Iterator<Item = Known> {
    BOSSES.iter().filter_map(|boss| {
        Some(Known {
            name: boss.name,
            area: boss.main_area,
            flag: boss.flags.first()?.0,
            params: boss.npc_param_ids,
        })
    })
}

fn find_boss(npc_param: u32, entity: u32, here: Option<(u32, [f32; 3])>) -> Option<&'static Boss> {
    // Entities are numbered like the flags of their boss.
    let has_entity = |boss: &&Boss| {
        let flag = boss.flags.first().map_or(0, |flag| flag.0);
        entity != 0 && entity / 10 == flag / 10
    };
    let distance = |boss: &Boss| {
        let (block, at) = here?;
        (boss.block_id as u32 == block || boss.boss_block_ids.contains(&(block as i32))).then(
            || {
                (0..3)
                    .map(|i| (boss.coords[i] - at[i]).powi(2))
                    .sum::<f32>()
                    .sqrt()
            },
        )
    };
    let nearest = |among: &mut dyn Iterator<Item = &'static Boss>| {
        among
            .filter(|boss| !boss.flags.is_empty())
            .filter_map(|boss| Some((boss, distance(boss)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    };
    let named: Vec<&Boss> = BOSSES
        .iter()
        .filter(|boss| boss.npc_param_ids.contains(&(npc_param as i32)))
        .collect();
    match named[..] {
        [] => BOSSES.iter().find(has_entity).or_else(|| {
            nearest(&mut BOSSES.iter())
                .filter(|(_, metres)| *metres <= ARENA)
                .map(|(boss, _)| boss)
        }),
        [boss] => Some(boss),
        // The same parameters are used in several places.
        _ => named
            .iter()
            .copied()
            .find(has_entity)
            .or_else(|| nearest(&mut named.iter().copied()).map(|(boss, _)| boss))
            .or(Some(named[0])),
    }
}

/// Whether the game has marked a boss as defeated.
pub fn is_defeated(flag: u32) -> SysResult<bool> {
    event::get_event(flag)
}

/// The name of a character model, for enemies that aren't bosses.
pub fn model_name(model: u32) -> Option<&'static str> {
    CHR_NAMES.get(&(model as i32)).copied()
}

/// What a weapon is called, with its upgrade. `None` for an empty hand.
pub fn weapon_name(id: i64) -> Option<String> {
    let id = u32::try_from(id).ok()?;
    // The last two digits are the upgrade, the two before them the affinity.
    let kind = id - id % 10_000;
    let weapon = crate::resources::items::weapons::WEAPONS
        .iter()
        .find(|weapon| weapon.id == kind)?;
    Some(match id % 100 {
        0 => weapon.name.to_string(),
        upgrade => format!("{} +{upgrade}", weapon.name),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use veyveytool_memory::{
        game_version::{EldenRingVersion, GameVersion},
        testing::FakeGame,
    };

    fn name(npc_param: u32, entity: u32, here: Option<(u32, [f32; 3])>) -> Option<&'static str> {
        find_boss(npc_param, entity, here).map(|boss| boss.name)
    }

    #[test]
    fn every_form_of_a_boss_is_the_same_boss() {
        let maliketh = Some("Maliketh, the Black Blade");
        assert_eq!(name(21_101_072, 13_000_800, None), maliketh);
        // Beast Clergyman isn't in the table.
        assert_eq!(name(21_100_072, 13_000_801, None), maliketh);
        assert_eq!(name(1, 0, None), None);
    }

    #[test]
    fn two_bosses_with_the_same_parameters_are_told_apart_by_the_entity() {
        // Both are in Liurnia, and the first one's row comes first.
        let south = Some("Night's Cavalry (South)");
        assert_eq!(name(31_500_020, 1_039_430_800, None), south);
        // Someone standing where the other one is doesn't change that.
        let north = (1_009_004_544, [30.83, 323.72, -26.14]);
        assert_eq!(name(31_500_020, 1_039_430_800, Some(north)), south);
    }

    #[test]
    fn what_players_have_instead_of_an_ai_is_not_read_as_one() {
        let [player, progress, boss, control, ai] =
            [1, 2, 3, 4, 5].map(|place| place * 0x1000_0000u64);
        let mut game = FakeGame::new(GameVersion::EldenRing(EldenRingVersion::Version2_7_2));
        game.put(player + 0x580, progress);
        // Not an address.
        game.put(progress + 0xc0, 0x0003_0000_0000_0000u64);
        game.put(boss + 0x580, control);
        game.put(control + 0xa8, boss);
        game.put(control + 0xc0, ai);
        game.run(|| {
            assert_eq!(ai_of(player).unwrap(), None);
            assert_eq!(ai_of(boss).unwrap(), Some(ai));
        });
    }

    /// Each boss's script uses its names in another order.
    #[test]
    fn what_a_script_drew_is_found_by_its_name() {
        let table = |entries: &[(&str, u32)]| {
            let mut table = Vec::new();
            for (place, (name, value)) in entries.iter().enumerate() {
                table.extend([0; 4]);
                table.extend(value.to_le_bytes());
                table.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
                table.resize((place + 1) * NAMED_SIZE, 0);
            }
            table
        };
        let maliketh = table(&[
            ("BackAndSide_BackLife_AAA", 1),
            ("BackLife_AAA", 2),
            ("BackDist_AAA", 3),
        ]);
        assert_eq!(find_named(&maliketh, DRAWN), Some(2));
        let soldier = table(&[("DisableFearOfFire", 4)]);
        assert_eq!(find_named(&soldier, DRAWN), None);
    }

    #[test]
    fn what_a_script_kept_is_read_from_the_recorded_memory() {
        // From 0x6c0 on, as [`memory`] begins.
        let mut memory = vec![0; 0x8910];
        let mut put = |at: usize, bytes: &[u8]| {
            memory[at - 0x6c0..][..bytes.len()].copy_from_slice(bytes);
        };
        put(0x6cc + 4 * 7, &40f32.to_le_bytes());
        put(0x8fcc, &2u32.to_le_bytes());
        for (place, (name, value)) in [("Phase", 1f32), ("BackLife_AAA", 0.5)].iter().enumerate() {
            let entry = 0x7cc + place * 0x88;
            put(entry + 4, &value.to_le_bytes());
            let letters: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            put(entry + 8, &letters);
        }
        let kept = kept(&memory);
        assert_eq!((kept.numbers[&7], kept.numbers[&6]), (40., 0.));
        let named = [("BackLife_AAA".into(), 0.5), ("Phase".into(), 1.)];
        assert_eq!(kept.named, named.into());
        // Fights from before it was recorded have none.
        assert_eq!(super::kept(&[]), Kept::default());
    }

    #[test]
    fn a_weapon_keeps_its_name_with_an_affinity_and_upgrades() {
        // From the item table: 0x2ed830.
        let name = |id| weapon_name(id).unwrap();
        assert_eq!(name(3_070_000), "Alabaster Lord's Sword");
        assert_eq!(name(3_070_207), "Alabaster Lord's Sword +7");
        // Bare hands.
        assert_eq!(weapon_name(110_000), None);
        assert_eq!(weapon_name(-1), None);
    }

    #[test]
    fn an_unknown_form_is_the_boss_fought_there() {
        let boss = BOSSES
            .iter()
            .find(|boss| boss.name.starts_with("Fire Giant"))
            .unwrap();
        let [x, y, z] = boss.coords;
        let block = boss.block_id as u32;
        assert_eq!(name(1, 0, Some((block, [x + 40., y, z]))), Some(boss.name));
        assert_eq!(name(1, 0, Some((block, [x + 900., y, z]))), None);
        assert_eq!(name(1, 0, Some((block + 1, [x, y, z]))), None);
    }
}
