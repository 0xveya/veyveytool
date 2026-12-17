use {
    crate::offsets::module_offsets::BasePointer,
    std::sync::{LazyLock, Mutex, MutexGuard},
    veyveytool_game::pointer_cache::{PointerCache, PointerKey},
    veyveytool_memory::{
        address::{ChainReadExt, Pointer},
        sys::{read_pointer, sys_error::SysResult},
    },
};

pub(crate) static POINTER_CACHE: LazyLock<Mutex<PointerCache<ResolvedPtr>>> =
    LazyLock::new(|| Mutex::new(PointerCache::new()));

pub fn pointer_cache() -> MutexGuard<'static, PointerCache<ResolvedPtr>> {
    POINTER_CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Debug, Hash, Eq, PartialEq, Clone, Copy, strum::EnumCount)]
pub(crate) enum ResolvedPtr {
    WorldChrManImp,
    GameDataMan,
    MenuMan,
    EventFlagMan,
    CSDlc,
    PlayerGameData,
    SprjFlipperImp,
    PlayerIns,
}

impl PointerKey for ResolvedPtr {
    veyveytool_game::pointer_key_index!();

    fn lookup(
        cache: &mut PointerCache<Self>,
        key: Self,
        _base: Option<Pointer>,
    ) -> SysResult<Pointer>
    where
        Self: Sized,
    {
        match key {
            ResolvedPtr::WorldChrManImp => read_pointer(BasePointer::WorldChrManImp),
            ResolvedPtr::GameDataMan => read_pointer(BasePointer::GameDataMan),
            ResolvedPtr::MenuMan => read_pointer(BasePointer::MenuMan),
            ResolvedPtr::EventFlagMan => read_pointer(BasePointer::EventFlagMan),
            ResolvedPtr::SprjFlipperImp => read_pointer(BasePointer::SprjFlipperImp),
            ResolvedPtr::CSDlc => read_pointer(BasePointer::CsDlc),
            ResolvedPtr::PlayerGameData => cache.lookup(ResolvedPtr::GameDataMan).read_ptr(0x10),
            ResolvedPtr::PlayerIns => cache.lookup(ResolvedPtr::WorldChrManImp).read_ptr(0x80),
        }
    }
}

impl ResolvedPtr {
    pub fn get(self) -> SysResult<Pointer> {
        pointer_cache().lookup(self)
    }
}
