use {
    crate::{
        camera,
        mem::{run_custom_function, run_game_function},
        offsets::{code_cave::CaveAddr, module_offsets::Function},
        resources::ASM,
        utils::found,
    },
    anyhow::ensure,
    veyveytool_game::{
        command::NOTHING_TO_REPEAT,
        effects::{self, ActiveEffect},
        pointer_cache::{PointerCache, PointerKey},
    },
    veyveytool_memory::{
        address::{ChainReadExt, POINTER, Pointer},
        asm::DWORD,
        attached::version,
        game_version::DarkSouls3Version::{self, *},
        sys::{call::Arg, read, read_pointer, sys_error::SysResult, write},
    },
};

/// `ChrDataModule`: one bit among its flags.
const NO_DAMAGE: (i32, u8) = (0x1c0, 1 << 1);
/// `SuperArmorModule`: poise doesn't go down.
const INFINITE_POISE: (i32, u8) = (0x10, 1 << 0);
const HIT_RADIUS: u64 = 0x370;
/// `AiThink`: the act it is made to do, and the one it did last.
const FORCED_ACT: i32 = 0xb681;
const LAST_ACT: i32 = 0xb682;
/// `AiThink`: what its battle script counts with.
const NUMBERS: i32 = 0x6bc;
/// What the events of a map call a character.
const EVENT_ID: u64 = 0x1a1c;
/// `EventModule`: the animation to play next.
const REQUESTED_ANIMATION: i32 = 0x20;
/// Where a character keeps which map block it is in.
const BLOCK: (u64, i32, i32) = (0x1ac8, 0x18, 0x4e8);

const EFFECT: effects::Layout = effects::Layout {
    id: 0x60,
    next: 0x78,
    time_left: 0x0,
    duration: 0x4,
};

/// The bits [`ChrIns::flag`] reads: which byte, and which bit in it.
#[derive(Clone, Copy)]
pub enum Flag {
    NoHit,
    NoAttack,
    NoMove,
    DisableAi,
    InfiniteConsumables,
}

impl Flag {
    fn place(self) -> (i32, u8) {
        match self {
            Self::NoHit => (0, 1 << 5),
            Self::NoAttack => (0, 1 << 6),
            Self::NoMove => (0, 1 << 7),
            Self::DisableAi => (1, 1 << 3),
            Self::InfiniteConsumables => (2, 1 << 3),
        }
    }
}

/// How far a status has built up. `max` is where it takes hold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resistance {
    pub current: i32,
    pub max: i32,
    pub immune: bool,
}

pub struct ChrIns {
    pub base: Pointer,
    pub pointers: PointerCache<ResolvedChrPtr>,
}

impl ChrIns {
    pub fn get_hp(&mut self) -> SysResult<i32> {
        self.get_ptr(ResolvedChrPtr::DataModule)
            .add_offset(0xd8)
            .read::<i32>()
    }

    pub fn set_hp(&mut self, val: i32) -> SysResult {
        self.get_ptr(ResolvedChrPtr::DataModule)
            .add_offset(0xd8)
            .write::<i32>(val)
    }

    pub fn get_max_hp(&mut self) -> SysResult<i32> {
        self.get_ptr(ResolvedChrPtr::DataModule)
            .add_offset(0xdc)
            .read::<i32>()
    }

    pub fn get_hp_pct(&mut self) -> SysResult<f32> {
        let (current, max) = (self.get_hp()?, self.get_max_hp()?);
        Ok(if max == 0 {
            0.
        } else {
            current as f32 / max as f32 * 100.
        })
    }

    pub fn set_hp_pct(&mut self, pct: f32) -> anyhow::Result<()> {
        let hp = veyveytool_game::health::from_percent(pct, self.get_max_hp()?)?;
        Ok(self.set_hp(hp)?)
    }

    pub fn fp(&mut self) -> SysResult<Pointer> {
        self.get_ptr(ResolvedChrPtr::DataModule).add_offset(0xe4)
    }

    pub fn stamina(&mut self) -> SysResult<Pointer> {
        self.get_ptr(ResolvedChrPtr::DataModule).add_offset(0xf0)
    }

    pub fn is_no_damage(&mut self) -> SysResult<bool> {
        let (at, bit) = NO_DAMAGE;
        self.get_ptr(ResolvedChrPtr::DataModule)
            .add_offset(at)
            .is_bit_set(bit)
    }

    pub fn set_no_damage(&mut self, state: bool) -> SysResult {
        let (at, bit) = NO_DAMAGE;
        self.get_ptr(ResolvedChrPtr::DataModule)
            .add_offset(at)
            .set_bit(bit, state)
    }

    pub fn is_infinite_poise(&mut self) -> SysResult<bool> {
        let (at, bit) = INFINITE_POISE;
        self.get_ptr(ResolvedChrPtr::SuperArmorModule)
            .add_offset(at)
            .is_bit_set(bit)
    }

    pub fn set_infinite_poise(&mut self, state: bool) -> SysResult {
        let (at, bit) = INFINITE_POISE;
        self.get_ptr(ResolvedChrPtr::SuperArmorModule)
            .add_offset(at)
            .set_bit(bit, state)
    }

    pub fn flag(&self, flag: Flag) -> SysResult<bool> {
        let (byte, bit) = flag.place();
        Ok(self.base + flags_offset() + byte).is_bit_set(bit)
    }

    pub fn set_flag(&self, flag: Flag, state: bool) -> SysResult {
        let (byte, bit) = flag.place();
        Ok(self.base + flags_offset() + byte).set_bit(bit, state)
    }

    /// How fast its animations play, 1 is the game's own speed.
    pub fn animation_speed(&mut self) -> SysResult<Pointer> {
        let at = match version::<DarkSouls3Version>() {
            Some(v) if v <= Version1_8_0 => 0xa38,
            _ => 0xa58,
        };
        self.get_ptr(ResolvedChrPtr::BehaviorModule).add_offset(at)
    }

    pub fn animation(&mut self) -> SysResult<i32> {
        self.get_ptr(ResolvedChrPtr::TimeActModule)
            .add_offset(0xd0)
            .read::<i32>()
    }

    /// The act of its battle script it did last.
    pub fn last_act(&mut self) -> SysResult<u8> {
        self.get_ptr(ResolvedChrPtr::AiThink)
            .add_offset(LAST_ACT)
            .read::<u8>()
    }

    /// The act it is made to repeat.
    pub fn repeating_act(&mut self) -> SysResult<Option<u8>> {
        let act = self
            .get_ptr(ResolvedChrPtr::AiThink)
            .add_offset(FORCED_ACT)
            .read::<u8>()?;
        Ok((act != 0).then_some(act))
    }

    /// Makes it do `act` over and over. 0 lets it pick by itself again.
    pub fn repeat_act(&mut self, act: u8) -> SysResult {
        self.get_ptr(ResolvedChrPtr::AiThink)
            .add_offset(FORCED_ACT)
            .write::<u8>(act)
    }

    /// Only debugging in the scripts of the game looks at it.
    pub fn set_last_act(&mut self, act: u8) -> SysResult {
        self.get_ptr(ResolvedChrPtr::AiThink)
            .add_offset(LAST_ACT)
            .write::<u8>(act)
    }

    pub fn set_number(&mut self, index: u8, value: f32) -> SysResult {
        self.get_ptr(ResolvedChrPtr::AiThink)
            .add_offset(NUMBERS + i32::from(index) * 4)
            .write::<f32>(value)
    }

    /// What the events of the map call it, 0 if they don't.
    pub fn event_id(&self) -> SysResult<u32> {
        read::<u32>(self.base + EVENT_ID)
    }

    pub fn play_animation(&mut self, id: i32) -> SysResult {
        let request = self.get_ptr(ResolvedChrPtr::EventModule)? + REQUESTED_ANIMATION;
        write::<i32>(request, id)
    }

    /// Calls a function that takes a character and an effect.
    pub(crate) fn change_effect(&self, function: Function, id: u32) -> anyhow::Result<()> {
        let args = [Arg::Ptr(self.base), Arg::U32(id), Arg::U32(0)];
        run_game_function(found(function, "Changing effects")?, &args)
    }

    pub fn repeat_last_act(&mut self, state: bool) -> anyhow::Result<()> {
        let act = if state { self.last_act()? } else { 0 };
        ensure!(!state || act != 0, NOTHING_TO_REPEAT);
        Ok(self.repeat_act(act)?)
    }

    /// Its row of the `NpcParam` table.
    fn npc_param(&mut self) -> SysResult<Pointer> {
        self.get_ptr(ResolvedChrPtr::AiThink).read_ptr(0x20)
    }

    /// Poison, toxic, bleed and frost.
    pub fn resistances(&mut self) -> SysResult<[Resistance; 4]> {
        let meters = self
            .get_ptr(ResolvedChrPtr::ResistModule)
            .add_offset(0x10)
            .read::<[i32; 10]>()?;
        let npc = self.npc_param()?;
        let [poison, toxic] = read::<[i32; 2]>(npc + 0x60)?;
        let [bleed, _, frost] = read::<[i32; 3]>(npc + 0x170)?;
        let meter = |index: usize, immune| Resistance {
            current: meters[index],
            max: meters[index + 5],
            immune,
        };
        Ok([
            meter(0, poison == 30000),
            meter(1, toxic == 30010),
            meter(2, bleed == 30020),
            meter(4, frost == 30040),
        ])
    }

    /// Damage taken in standard, slash, strike, thrust, magic, fire, lightning
    /// and dark order, 1.0 is full damage.
    pub fn defenses(&mut self) -> SysResult<[f32; 8]> {
        self.npc_param().add_offset(0x19c).read()
    }

    pub fn active_effects(&mut self) -> anyhow::Result<Vec<ActiveEffect>> {
        let first = self.get_ptr(ResolvedChrPtr::SpecialEffect).read_ptr(0x8)?;
        let mut found = Vec::new();
        effects::any::<0x80>(first, &EFFECT, |effect| {
            found.push(effect);
            false
        })?;
        Ok(found)
    }

    /// The map block it is in, like `0x1e010000` for m30_01.
    pub fn block_id(&self) -> SysResult<u32> {
        let (at, parts, block) = BLOCK;
        read_pointer(self.base + at)
            .read_ptr(parts)
            .add_offset(block)
            .read::<u32>()
    }

    /// How far around its middle attacks hit it.
    pub fn hit_radius(&mut self) -> SysResult<f32> {
        read::<f32>(self.get_ptr(ResolvedChrPtr::PhysicsModule)? + HIT_RADIUS)
    }

    pub fn kill(&mut self) -> SysResult {
        self.set_hp(0)
    }

    pub fn poise(&mut self) -> SysResult<Poise> {
        self.get_ptr(ResolvedChrPtr::SuperArmorModule)
            .add_offset(0x28)
            .read::<Poise>()
    }

    pub fn chr_id(&mut self) -> SysResult<u32> {
        let digits = self
            .get_ptr(ResolvedChrPtr::DataModule)
            .add_offset(0x132)
            .read::<[u16; 4]>()?;
        Ok(chr_id_from_utf16(digits))
    }

    /// Where it is and the angle it faces, as [`crate::camera::player`] gives
    /// yours.
    pub fn place(&mut self) -> SysResult<([f32; 3], f32)> {
        let physics = self.get_ptr(ResolvedChrPtr::PhysicsModule)?;
        let position = read::<[f32; 3]>(physics + camera::POSITION)?;
        Ok((position, read::<f32>(physics + camera::ANGLE)?))
    }
}

impl ChrIns {
    pub fn new(pointer: Pointer) -> Self {
        ChrIns {
            base: pointer,
            pointers: PointerCache::new_with_base(pointer),
        }
    }

    /// The character with this [`event_id`](Self::event_id).
    pub fn from_event_id(id: u32) -> anyhow::Result<Self> {
        let look_up = found(Function::ChrInsByEventId, "Finding a character")?;
        let mut fun = ASM.get_function("chr_ins_by_event_id");
        fun.patch::<DWORD>("event_id", id);
        fun.patch::<POINTER>("fn_chr_ins", look_up);
        fun.patch::<POINTER>("looked_up", CaveAddr::LookedUpCharacter);
        run_custom_function(fun)?;
        let pointer = read_pointer(CaveAddr::LookedUpCharacter)?;
        ensure!(!pointer.is_null(), "Character {id} is not loaded");
        Ok(Self::new(pointer))
    }

    pub fn get_ptr(&mut self, pointer: ResolvedChrPtr) -> SysResult<Pointer> {
        self.pointers.lookup(pointer)
    }
}

#[derive(Debug, Hash, Eq, PartialEq, Clone, Copy, strum::EnumCount)]
pub enum ResolvedChrPtr {
    Modules,
    TimeActModule,
    DataModule,
    ResistModule,
    BehaviorModule,
    SuperArmorModule,
    EventModule,
    PhysicsModule,
    AiThink,
    SpecialEffect,
}

impl PointerKey for ResolvedChrPtr {
    veyveytool_game::pointer_key_index!();

    fn lookup(
        cache: &mut PointerCache<Self>,
        key: Self,
        base: Option<Pointer>,
    ) -> SysResult<Pointer>
    where
        Self: Sized,
    {
        let base = base.unwrap();

        match key {
            ResolvedChrPtr::Modules => read_pointer(base + modules_offset()),
            ResolvedChrPtr::TimeActModule => cache.lookup(ResolvedChrPtr::Modules).read_ptr(0x10),
            ResolvedChrPtr::DataModule => cache.lookup(ResolvedChrPtr::Modules).read_ptr(0x18),
            ResolvedChrPtr::ResistModule => cache.lookup(ResolvedChrPtr::Modules).read_ptr(0x20),
            ResolvedChrPtr::BehaviorModule => cache.lookup(ResolvedChrPtr::Modules).read_ptr(0x28),
            ResolvedChrPtr::SuperArmorModule => {
                cache.lookup(ResolvedChrPtr::Modules).read_ptr(0x40)
            }
            ResolvedChrPtr::EventModule => cache.lookup(ResolvedChrPtr::Modules).read_ptr(0x58),
            ResolvedChrPtr::PhysicsModule => cache.lookup(ResolvedChrPtr::Modules).read_ptr(0x68),
            ResolvedChrPtr::AiThink => read_pointer(base + 0x58).read_ptr(0x320),
            ResolvedChrPtr::SpecialEffect => read_pointer(base + 0x11c8),
        }
    }
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy, bytemuck::AnyBitPattern)]
pub struct Poise {
    pub current: f32,
    pub max: f32,
    _unk: f32,
    pub timer: f32,
}

pub fn modules_offset() -> i32 {
    match version::<DarkSouls3Version>() {
        Some(v) if v < Version1_12_0 => 0x1f80,
        Some(Version1_12_0) => 0x1f88,
        _ => 0x1f90,
    }
}

fn flags_offset() -> i32 {
    modules_offset() - 0xa8
}

/// Parses the four UTF-16 digits of a character id (`c1234` without the `c`).
/// Anything that isn't four ASCII digits reads as 0.
fn chr_id_from_utf16(digits: [u16; 4]) -> u32 {
    digits
        .iter()
        .try_fold(0u32, |id, &unit| {
            let digit = char::from_u32(unit.into())?.to_digit(10)?;
            Some(id * 10 + digit)
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::chr_id_from_utf16;

    #[test]
    fn chr_id_parses_four_digits() {
        let utf16 =
            |s: &str| -> [u16; 4] { s.encode_utf16().collect::<Vec<_>>().try_into().unwrap() };
        assert_eq!(chr_id_from_utf16(utf16("5260")), 5260);
        assert_eq!(chr_id_from_utf16(utf16("0100")), 100);
        assert_eq!(chr_id_from_utf16(utf16("12x4")), 0);
        assert_eq!(chr_id_from_utf16([0xd800, 0, 0, 0]), 0);
    }
}
