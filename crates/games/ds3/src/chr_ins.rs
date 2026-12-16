use {
    crate::resources::chr_names::CHR_NAMES,
    veyveytool_game_macros::GameObject,
    veyveytool_game::pointer_cache::{PointerCache, PointerKey},
    strum::EnumIter,
    veyveytool_memory::{
        address::{ChainReadExt, Pointer},
        attached::version,
        game_version::DarkSouls3Version::{self, *},
        sys::{read_pointer, sys_error::SysResult},
    },
};

#[derive(GameObject)]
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
        let utf16_bytes = self
            .get_ptr(ResolvedChrPtr::DataModule)
            .add_offset(0x132)
            .read::<[u16; 4]>()?;

        let value: u32 = String::from_utf16(&utf16_bytes)
            .unwrap()
            .parse()
            .unwrap_or_default();

        Ok(value)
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

#[derive(Debug, Hash, Eq, PartialEq, Clone, Copy, EnumIter)]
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

#[derive(Debug, Default)]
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
