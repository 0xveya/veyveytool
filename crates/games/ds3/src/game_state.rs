use {
    crate::{
        chr_ins::Flag,
        obj_refs::{self, PLAYER},
        offsets::{code_cave::CaveAddr, module_offsets::BasePointer},
        pointer_cache::pointer_cache,
    },
    std::sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    veyveytool_game::restore::{Owed, Switch},
    veyveytool_memory::{
        address::{Address, holds_object},
        sys::{read, sys_error::SysResult, write},
    },
};

pub(crate) static GAME_STATE: LazyLock<GameState> = LazyLock::new(GameState::default);

/// What a load takes from the player's character.
const AFTER_LOADING: &[Switch] = &[
    Switch {
        name: "No Damage",
        is_wanted: || is_wanted(StateFlag::NoDamage),
        turn_on: || Ok(PLAYER.obj()?.set_no_damage(true)?),
    },
    Switch {
        name: "No Hit",
        is_wanted: || is_wanted(StateFlag::NoHit),
        turn_on: || Ok(PLAYER.obj()?.set_flag(Flag::NoHit, true)?),
    },
    Switch {
        name: "Infinite Poise",
        is_wanted: || is_wanted(StateFlag::InfinitePoise),
        turn_on: || Ok(PLAYER.obj()?.set_infinite_poise(true)?),
    },
    Switch {
        name: "Infinite Consumables",
        is_wanted: || is_wanted(StateFlag::InfiniteConsumables),
        turn_on: || Ok(PLAYER.obj()?.set_flag(Flag::InfiniteConsumables, true)?),
    },
];

/// The switches in [`AFTER_LOADING`], kept in the game so that every window
/// and command sees them.
#[derive(Clone, Copy, strum::EnumCount)]
pub enum StateFlag {
    NoDamage,
    NoHit,
    InfinitePoise,
    InfiniteConsumables,
}

pub fn is_flag(flag: StateFlag) -> SysResult<bool> {
    read::<u8>(CaveAddr::StateFlags.ptr() + flag as u64).map(|on| on != 0)
}

fn is_wanted(flag: StateFlag) -> bool {
    is_flag(flag).unwrap_or(false)
}

pub fn set_flag(flag: StateFlag, state: bool) -> SysResult {
    write::<u8>(CaveAddr::StateFlags.ptr() + flag as u64, u8::from(state))
}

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
        let Ok(loaded) = loaded() else { return };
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
    }
    fn on_unloaded(&self) {
        self.owed.clear();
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
