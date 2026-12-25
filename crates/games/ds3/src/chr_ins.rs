use {
    crate::{camera, resources::chr_names::CHR_NAMES},
    veyveytool_game::pointer_cache::{PointerCache, PointerKey},
    veyveytool_memory::{
        address::{ChainReadExt, Pointer},
        attached::version,
        game_version::DarkSouls3Version::{self, *},
        sys::{read, read_pointer, sys_error::SysResult},
    },
};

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

    pub fn name_from_chr_id(&mut self) -> &'static str {
        let chr_id = self.chr_id().unwrap_or_default();
        CHR_NAMES.get(&chr_id).map_or("", |v| *v)
    }
}

impl ChrIns {
    pub fn new(pointer: Pointer) -> Self {
        ChrIns {
            base: pointer,
            pointers: PointerCache::new_with_base(pointer),
        }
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
