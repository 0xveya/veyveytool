use {
    crate::{
        obj_refs::{self, PLAYER},
        offsets::module_offsets::BasePointer,
        pointer_cache::pointer_cache,
    },
    std::sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    veyveytool_memory::{address::holds_object, sys::sys_error::SysResult},
};

pub(crate) static GAME_STATE: LazyLock<GameState> = LazyLock::new(GameState::default);

#[derive(Default)]
pub struct GameState {
    pub loaded: AtomicBool,
}

impl GameState {
    pub fn init(&self) {
        self.loaded.store(is_loaded(), Ordering::Relaxed);
    }
    pub fn update(&self) {
        let Ok(loaded) = loaded() else { return };
        if loaded {
            PLAYER.find_missing();
            if !self.loaded.load(Ordering::Relaxed) {
                self.loaded.store(true, Ordering::Relaxed);
                self.on_loaded();
            }
        } else if self.loaded.load(Ordering::Relaxed) {
            self.on_unloaded();
            self.loaded.store(false, Ordering::Relaxed);
        }
    }
    fn on_loaded(&self) {
        pointer_cache().clear_pointers();
        PLAYER.update();
    }
    fn on_unloaded(&self) {
        pointer_cache().clear_pointers();
        PLAYER.update();
        obj_refs::clear_target();
    }
}

pub fn is_loaded() -> bool {
    loaded().unwrap_or(false)
}

/// Whether the player is there, or an error when that can't be read right now.
pub fn loaded() -> SysResult<bool> {
    holds_object(BasePointer::WorldChrManImp, 0x80)
}
