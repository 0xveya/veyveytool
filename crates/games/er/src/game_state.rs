use {
    crate::{
        chr_ins::ChrIns,
        obj_refs::{PLAYER, TORRENT},
        offsets::{
            code_cave::CaveAddr, cs_dlc_imp, game_data_man, menu_man, module_offsets::BasePointer,
            world_chr_man,
        },
        player,
        pointer_cache::pointer_cache,
        target::target,
        utility,
    },
    std::sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    veyveytool_memory::{
        address::{Address, ChainReadExt, holds_object},
        appdata::log_failed,
        slice_ops::*,
        sys::{read, read_pointer, sys_error::SysResult, write, write_address},
    },
};

pub(crate) static GAME_STATE: LazyLock<GameState> = LazyLock::new(GameState::default);

pub(crate) static STATE_FLAGS: LazyLock<StateFlags> = LazyLock::new(StateFlags::default);

#[derive(Default)]
pub struct GameState {
    pub loaded: AtomicBool,
    has_invoked_load_delayed: AtomicBool,
    pub dlc: AtomicBool,
}

#[derive(Default)]
pub struct StateFlags {
    buffer: Mutex<[u8; 0x20]>,
}

impl GameState {
    pub fn init(&self) {
        let loaded = is_loaded();
        self.loaded.store(loaded, Ordering::Relaxed);
        self.has_invoked_load_delayed
            .store(loaded, Ordering::Relaxed);
        self.dlc.store(is_dlc_available(), Ordering::Relaxed);
    }

    pub fn update(&self) {
        // A load restores what the flags say, once. Without them it has to wait.
        let Ok(loaded) = loaded().and_then(|loaded| STATE_FLAGS.update().map(|()| loaded)) else {
            return;
        };
        if loaded {
            if !self.has_invoked_load_delayed.load(Ordering::Relaxed) && is_faded_in() {
                self.on_load_delayed();
                self.has_invoked_load_delayed.store(true, Ordering::Relaxed);
            }
            if !self.loaded.load(Ordering::Relaxed) {
                self.loaded.store(true, Ordering::Relaxed);
                self.on_loaded();

                if is_new_game() {
                    self.on_new_game();
                }
            }
        } else if self.loaded.load(Ordering::Relaxed) {
            self.on_unloaded();
            self.has_invoked_load_delayed
                .store(false, Ordering::Relaxed);
            self.loaded.store(false, Ordering::Relaxed);
        }
    }

    fn on_loaded(&self) {
        self.dlc.store(is_dlc_available(), Ordering::Relaxed);
        STATE_FLAGS.on_loaded();
        pointer_cache().clear_pointers();
        PLAYER.update();
        TORRENT.update();
        // Nothing was targeted, or it is gone.
        let _ = restore_target();
    }

    fn on_load_delayed(&self) {
        STATE_FLAGS.on_load_delayed();
    }

    fn on_unloaded(&self) {
        crate::ez_state::reset();
        pointer_cache().clear_pointers();
        PLAYER.update();
        TORRENT.update();
        // Fails when nothing is targeted.
        let _ = save_target();
    }

    fn on_new_game(&self) {}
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

    pub fn on_loaded(&self) {
        if self.is_flag(StateFlag::PlayerNoDamage) {
            log_failed("Restore No Damage", player::set_no_damage(true));
        }
        if self.is_flag(StateFlag::RuneArc) {
            log_failed("Restore the rune arc", player::set_rune_arc(true));
        }
        if self.is_flag(StateFlag::StutterFix) {
            log_failed(
                "Restore the stutter fix",
                utility::StutterFix.set_in_game(true),
            );
        }
        if self.is_flag(StateFlag::Hitboxes) {
            log_failed("Restore hitboxes", utility::DrawHitboxes.set_in_game(true));
        }
    }

    pub fn on_load_delayed(&self) {
        if self.is_flag(StateFlag::Rfbs) {
            log_failed("Restore RFBS health", player::set_rfbs_hp());
        }
        if self.is_flag(StateFlag::TorrentNoDeath) {
            log_failed(
                "Restore No Death for Torrent",
                player::set_torrent_no_death(true),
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
    write::<u8>(
        CaveAddr::StateHandlerFlags.ptr() + flag_offset as u64,
        state as u8,
    )
}

fn save_target() -> SysResult {
    let handle = target()?.handle()?;
    write_address(CaveAddr::SavedHandle, handle)
}

fn restore_target() -> anyhow::Result<()> {
    let handle = read_pointer(CaveAddr::SavedHandle)?;
    if let Some(chr_ins) = ChrIns::from_handle(handle) {
        chr_ins.set_as_target()?;
    }
    Ok(())
}

#[repr(u64)]
pub enum StateFlag {
    PlayerNoDamage = 0x0,
    Rfbs = 0x1,
    RuneArc = 0x2,
    TorrentNoDeath = 0x3,
    StutterFix = 0x4,
    Hitboxes = 0x5,
}

pub fn is_loaded() -> bool {
    loaded().unwrap_or(false)
}

/// Whether the player is there, or an error when that can't be read right now.
fn loaded() -> SysResult<bool> {
    holds_object(BasePointer::WorldChrMan, world_chr_man::player_ins())
}

fn is_faded_in() -> bool {
    read_pointer(BasePointer::MenuMan)
        .add_offset(menu_man::is_fading())
        .read::<u8>()
        .map(|val| val == 0)
        .unwrap_or_default()
}

fn is_new_game() -> bool {
    read_pointer(BasePointer::GameDataMan)
        .add_offset(game_data_man::IGT)
        .read::<u64>()
        .map(|val| val < 5000)
        .unwrap_or_default()
}

fn is_dlc_available() -> bool {
    read_pointer(BasePointer::CsDlcImp)
        .add_offset(cs_dlc_imp::BYTE_FLAGS)
        .add_offset(cs_dlc_imp::flags::DLC_CHECK)
        .read::<u8>()
        .map(|val| val == 1)
        .unwrap_or_default()
}
