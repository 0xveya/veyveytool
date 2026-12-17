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
    WorldChrMan,
    GameMan,
    GameDataMan,
    SprjEventFlagMan,
    CsNowLoadingHelper,
    PlayerGameData,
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
            ResolvedPtr::WorldChrMan => read_pointer(BasePointer::WorldChrMan),
            ResolvedPtr::GameMan => read_pointer(BasePointer::GameMan),
            ResolvedPtr::GameDataMan => read_pointer(BasePointer::GameDataMan),
            ResolvedPtr::SprjEventFlagMan => read_pointer(BasePointer::SprjEventFlagMan),
            ResolvedPtr::CsNowLoadingHelper => read_pointer(BasePointer::CsNowLoadingHelper),
            ResolvedPtr::PlayerGameData => cache.lookup(ResolvedPtr::GameDataMan).read_ptr(0x8),
            ResolvedPtr::PlayerIns => cache.lookup(ResolvedPtr::WorldChrMan).read_ptr(0x60),
        }
    }
}

impl ResolvedPtr {
    pub fn get(self) -> SysResult<Pointer> {
        pointer_cache().lookup(self)
    }
}
