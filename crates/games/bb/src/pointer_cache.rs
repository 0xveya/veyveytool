use {
    crate::{obj_refs, offsets::module_offsets::BasePointer},
    std::sync::{LazyLock, Mutex, MutexGuard},
    strum::EnumIter,
    veyveytool_game::pointer_cache::{PointerCache, PointerKey},
    veyveytool_memory::{
        address::{ChainReadExt, Pointer},
        sys::{read_pointer, sys_error::SysResult},
    },
};

pub(crate) static POINTER_CACHE: LazyLock<Mutex<PointerCache<ResolvedPtr>>> =
    LazyLock::new(|| Mutex::new(PointerCache::new()));

pub fn pointer_cache() -> MutexGuard<'static, PointerCache<ResolvedPtr>> {
    POINTER_CACHE.lock().unwrap()
}

#[derive(Debug, Hash, Eq, PartialEq, Clone, Copy, EnumIter)]
pub(crate) enum ResolvedPtr {
    WorldChrMan,
    WorldChrManDbg,
    GameMan,
    GameDataMan,
    SprjEventFlagMan,
    LockTgtMan,
    CsNowLoadingHelper,
    PlayerGameData,
    PlayerIns,
}

impl PointerKey for ResolvedPtr {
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
            ResolvedPtr::WorldChrManDbg => read_pointer(BasePointer::WorldChrManDbg),
            ResolvedPtr::GameMan => read_pointer(BasePointer::GameMan),
            ResolvedPtr::GameDataMan => read_pointer(BasePointer::GameDataMan),
            ResolvedPtr::SprjEventFlagMan => read_pointer(BasePointer::SprjEventFlagMan),
            ResolvedPtr::LockTgtMan => read_pointer(BasePointer::LockTgtMan),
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

pub fn load_all_pointers() {
    pointer_cache().load_all_pointers();
    obj_refs::PLAYER.load_all_pointers();
    obj_refs::TARGET.load_all_pointers();
}

pub fn global_pointers() -> Vec<(String, u64)> {
    pointer_cache().pointers()
}

pub fn player_pointers() -> Vec<(String, u64)> {
    obj_refs::PLAYER.pointers()
}

pub fn target_pointers() -> Vec<(String, u64)> {
    obj_refs::TARGET.pointers()
}
