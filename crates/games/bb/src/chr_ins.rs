use {
    crate::resources::chr_names::CHR_NAMES,
    anyhow::ensure,
    veyveytool_game_macros::GameObject,
    veyveytool_game::pointer_cache::{PointerCache, PointerKey},
    strum::EnumIter,
    veyveytool_memory::{
        address::{ChainReadExt, Pointer},
        sys::{read, read_pointer, sys_error::SysResult},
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
            .add_offset(0xf8)
            .read::<i32>()
    }

    pub fn set_hp(&mut self, val: i32) -> SysResult {
        self.get_ptr(ResolvedChrPtr::DataModule)
            .add_offset(0xf8)
            .write::<i32>(val)
    }

    pub fn max_hp(&mut self) -> SysResult<i32> {
        self.get_ptr(ResolvedChrPtr::DataModule)
            .add_offset(0xfc)
            .read::<i32>()
    }

    pub fn get_hp_pct(&mut self) -> SysResult<f32> {
        let current = self.get_hp()?;
        let max = self.max_hp()?;
        if max == 0 {
            return Ok(0.0);
        }
        Ok((current as f32 / max as f32) * 100.0)
    }

    pub fn set_hp_pct(&mut self, pct: f32) -> anyhow::Result<()> {
        let max = self.max_hp()?;
        ensure!(
            max != 0,
            "Could not set hp percentage: Tried to divide by zero"
        );
        let val = (pct * max as f32) / 100.0;
        Ok(self.set_hp(val as i32)?)
    }

    pub fn current_animation(&mut self) -> SysResult<u16> {
        self.get_ptr(ResolvedChrPtr::TimeActModule)
            .add_offset(0xcc)
            .read::<u16>()
    }

    pub fn last_act(&mut self) -> SysResult<u8> {
        self.get_ptr(ResolvedChrPtr::AiThink)
            .add_offset(0xa62)
            .read::<u8>()
    }

    pub fn set_repeat_last_act(&mut self, state: bool) -> SysResult {
        let val = if state { self.last_act()? } else { 0x0 };
        self.get_ptr(ResolvedChrPtr::AiThink)
            .add_offset(0xa61)
            .write::<u8>(val)
    }

    pub fn is_repeat_act(&mut self) -> SysResult<bool> {
        self.get_ptr(ResolvedChrPtr::AiThink)
            .add_offset(0xa61)
            .read::<u8>()
            .map(|val| val != 0x0)
    }

    pub fn repeat_act(&mut self, act: u8) -> SysResult {
        self.get_ptr(ResolvedChrPtr::AiThink)
            .add_offset(0xa61)
            .write::<u8>(act)
    }

    pub fn chr_id(&mut self) -> SysResult<u32> {
        read::<u32>(self.base + 0x74)
    }

    pub fn name_from_chr_id(&mut self) -> &'static str {
        let chr_id = self.chr_id().unwrap_or_default();
        CHR_NAMES.get(&chr_id).map_or("", |v| *v)
    }

    pub fn get_angle(&mut self) -> SysResult<f32> {
        self.get_ptr(ResolvedChrPtr::PhysicsModule)
            .add_offset(0x1d4)
            .read::<f32>()
    }

    pub fn get_coords(&mut self) -> SysResult<[f32; 3]> {
        self.get_ptr(ResolvedChrPtr::PhysicsModule)
            .add_offset(0x1e0)
            .read::<[f32; 3]>()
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
    PhysicsModule,
    ComManipulator,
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
            ResolvedChrPtr::Modules => read_pointer(base + 0x3b0),
            ResolvedChrPtr::TimeActModule => cache.lookup(ResolvedChrPtr::Modules).read_ptr(0x18),
            ResolvedChrPtr::DataModule => cache.lookup(ResolvedChrPtr::Modules).read_ptr(0x20),
            ResolvedChrPtr::PhysicsModule => cache.lookup(ResolvedChrPtr::Modules).read_ptr(0x68),
            ResolvedChrPtr::ComManipulator => read_pointer(base + 0x60),
            ResolvedChrPtr::AiThink => cache.lookup(ResolvedChrPtr::ComManipulator).read_ptr(0xb0),
        }
    }
}
