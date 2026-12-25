use {
    crate::{
        enemy, is_player_loaded,
        obj_refs::{self, PLAYER},
        offsets::{code_cave::CaveAddr, game_manager_imp, module_offsets::BasePointer},
        player::{self},
        pointer_cache::pointer_cache,
        utility,
    },
    std::sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    veyveytool_game::{
        restore::{Owed, Switch},
        warp::wait_until,
    },
    veyveytool_memory::{
        address::{Address, Pointer, holds_object},
        appdata::log_failed,
        slice_ops::*,
        sys::{read, sys_error::SysResult, write},
    },
};

pub(crate) static GAME_STATE: LazyLock<GameState> = LazyLock::new(GameState::default);

pub(crate) static STATE_FLAGS: LazyLock<StateFlags> = LazyLock::new(StateFlags::default);

#[derive(Default)]
pub struct GameState {
    pub loaded: AtomicBool,
    owed: Owed,
}

impl GameState {
    pub fn init(&self) {
        self.loaded.store(is_loaded(), Ordering::Relaxed);
    }
    pub fn update(&self) {
        // Tried again until it works.
        let _ = player::restore_level_check();
        // A load restores what the flags say, once. Without them it has to wait.
        let Ok(loaded) = loaded().and_then(|loaded| STATE_FLAGS.update().map(|()| loaded)) else {
            return;
        };
        if loaded {
            PLAYER.find_missing();
            self.owed.retry();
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
        self.owed.restore(AFTER_LOADING);
        log_failed(
            "Restore the list of enemies without AI",
            enemy::clear_disabled_targets(),
        );
    }
    fn on_unloaded(&self) {
        self.owed.clear();
        pointer_cache().clear_pointers();
        PLAYER.update();
        obj_refs::clear_target();
        enemy::act_logger().clear();
        STATE_FLAGS.on_unloaded();
    }
}

/// What a load takes away.
const AFTER_LOADING: &[Switch] = &[
    Switch {
        name: "No Death",
        is_wanted: || is_flag(StateFlag::PlayerNoDeath),
        turn_on: || Ok(player::player()?.set_no_death(true)?),
    },
    Switch {
        name: "No Hit",
        is_wanted: || is_flag(StateFlag::PlayerNoHit),
        turn_on: || Ok(player::player()?.set_no_hit(true)?),
    },
];

#[derive(Default)]
pub struct StateFlags {
    buffer: Mutex<[u8; 0x20]>,
}

impl StateFlags {
    /// Read the flags again. When that fails the last known ones stay.
    pub fn update(&self) -> SysResult {
        let flags = read::<[u8; 0x20]>(CaveAddr::StateHandlerFlags)?;
        *self
            .buffer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = flags;
        Ok(())
    }

    pub fn is_flag(&self, flag_offset: StateFlag) -> bool {
        read_from_slice::<u8>(
            &*self
                .buffer
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            flag_offset as u64,
        )
        .unwrap_or_default()
            != 0x0
    }

    pub fn on_unloaded(&self) {
        if self.is_flag(StateFlag::FastQuitout) {
            log_failed(
                "Restore the fast quitout",
                utility::FastQuitout.set_hook(true),
            );
        } else if utility::FastQuitout.is_hook().unwrap_or(false) {
            log_failed(
                "Restore the normal quitout",
                utility::FastQuitout.set_hook(false),
            );
        }
    }

    pub fn reset(&self) {
        let mut buffer = self
            .buffer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *buffer = [0x0; 0x20];
    }
}

pub fn is_flag(flag_offset: StateFlag) -> bool {
    STATE_FLAGS.is_flag(flag_offset)
}

pub fn set_flag(flag_offset: StateFlag, state: bool) -> SysResult {
    write::<u8>(flag_offset.address(), state as u8)
}

#[repr(u64)]
pub enum StateFlag {
    PlayerNoDeath = 0x0,
    FastQuitout = 0x1,
    PlayerNoHit = 0x2,
    // These four are read by the keep_health hook, in this order.
    PlayerNoDamage = 0x4,
    TargetNoDamage = 0x5,
    AllNoDamage = 0x6,
    AllNoDeath = 0x7,
}

impl StateFlag {
    pub fn address(self) -> Pointer {
        CaveAddr::StateHandlerFlags.ptr() + self as u64
    }
}

pub fn is_loaded() -> bool {
    loaded().unwrap_or(false)
}

/// Whether the player is there, or an error when that can't be read right now.
fn loaded() -> SysResult<bool> {
    holds_object(BasePointer::GameManagerImp, game_manager_imp::PLAYER_CTRL)
}

pub async fn wait_for_reload() -> anyhow::Result<()> {
    let is_loaded = || {
        GAME_STATE.update();
        is_player_loaded()
    };
    wait_until("The warp didn't start", || Ok(!is_loaded())).await?;
    wait_until("The game didn't finish loading", || Ok(is_loaded())).await
}
