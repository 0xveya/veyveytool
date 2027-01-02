use {
    crate::{
        chr_ins::ChrIns,
        obj_refs::{PLAYER, TORRENT, clear_target},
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
    veyveytool_game::restore::{Owed, Switch},
    veyveytool_memory::{
        address::{Address, ChainReadExt, holds_object},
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
    owed: Owed,
    pub dlc: AtomicBool,
}

/// What a load takes away, by when it can be set again.
const AFTER_LOADING: &[Switch] = &[
    Switch {
        name: "No Damage",
        is_wanted: || is_flag(StateFlag::PlayerNoDamage),
        turn_on: || Ok(player::set_no_damage(true)?),
    },
    Switch {
        name: "the rune arc",
        is_wanted: || is_flag(StateFlag::RuneArc),
        turn_on: || Ok(player::set_rune_arc(true)?),
    },
    Switch {
        name: "the stutter fix",
        is_wanted: || is_flag(StateFlag::StutterFix),
        turn_on: || Ok(utility::StutterFix.set_in_game(true)?),
    },
    Switch {
        name: "hitboxes",
        is_wanted: || is_flag(StateFlag::Hitboxes),
        turn_on: || Ok(utility::DrawHitboxes.set_in_game(true)?),
    },
    Switch {
        name: "fast dialogue",
        is_wanted: || is_flag(StateFlag::FastDialogue),
        turn_on: || Ok(crate::dialogue::set_fast(true)?),
    },
    // The game only sets it after its title screen.
    Switch {
        name: "no menu delay",
        is_wanted: || is_flag(StateFlag::NoMenuDelay),
        turn_on: || Ok(crate::scanned::skip_menu_delay(true)?),
    },
];
const AFTER_FADING_IN: &[Switch] = &[
    Switch {
        name: "RFBS health",
        is_wanted: || is_flag(StateFlag::Rfbs),
        turn_on: || Ok(player::set_rfbs_hp()?),
    },
    Switch {
        name: "No Death for Torrent",
        is_wanted: || is_flag(StateFlag::TorrentNoDeath),
        turn_on: || {
            // Not always there yet when the player is.
            TORRENT.find_missing();
            Ok(player::set_torrent_no_death(true)?)
        },
    },
];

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
            PLAYER.find_missing();
            self.owed.retry();
            if !self.loaded.load(Ordering::Relaxed) {
                self.loaded.store(true, Ordering::Relaxed);
                self.on_loaded();

                if is_new_game() {
                    self.on_new_game();
                }
            }
            if !self.has_invoked_load_delayed.load(Ordering::Relaxed) && is_faded_in() {
                self.on_load_delayed();
                self.has_invoked_load_delayed.store(true, Ordering::Relaxed);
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
        pointer_cache().clear_pointers();
        PLAYER.update();
        TORRENT.update();
        self.owed.restore(AFTER_LOADING);
        // Nothing was targeted, or it is gone.
        let _ = restore_target();
    }

    fn on_load_delayed(&self) {
        self.owed.restore(AFTER_FADING_IN);
    }

    fn on_unloaded(&self) {
        self.owed.clear();
        crate::ez_state::reset();
        pointer_cache().clear_pointers();
        PLAYER.update();
        TORRENT.update();
        // Fails when nothing is targeted.
        let _ = save_target();
        // Its character is freed. The handle finds it again after loading.
        clear_target();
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
    // An older handle must not come back when this one can't be read.
    write_address(CaveAddr::SavedHandle, 0x0)?;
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
    FastDialogue = 0x6,
    NoMenuDelay = 0x7,
    HideMelina = 0x8,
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

#[cfg(test)]
mod tests {
    use {
        super::*,
        crate::offsets::chr_ins,
        std::{
            sync::{Mutex, MutexGuard, PoisonError},
            time::Duration,
        },
        veyveytool_memory::{
            game_version::{EldenRingVersion, GameVersion},
            testing::{FakeGame, without_page},
        },
    };

    /// The player and the target belong to the whole process, so the tests that
    /// load and unload them take turns.
    static TURN: Mutex<()> = Mutex::new(());

    fn turn() -> MutexGuard<'static, ()> {
        TURN.lock().unwrap_or_else(PoisonError::into_inner)
    }

    const WORLD: u64 = 0x5000_0000;
    const PLAYER_INS: u64 = 0x5100_0000;
    const MODULES: u64 = 0x5200_0000;
    const DATA: u64 = 0x5300_0000;

    #[test]
    fn no_damage_is_set_again_after_a_loading_screen() {
        let _turn = turn();
        let version = GameVersion::EldenRing(EldenRingVersion::Version2_7_2);
        let ([world, flags], mut game) = FakeGame::new(version).run(|| {
            [
                BasePointer::WorldChrMan.u64_address(),
                CaveAddr::StateHandlerFlags.ptr().address,
            ]
        });
        game.put(world, WORLD)
            .put(flags, [0u8; 0x20])
            .put(PLAYER_INS + chr_ins::MODULES as u64, MODULES)
            .put(MODULES + chr_ins::CHR_DATA_MODULE as u64, DATA)
            .put(DATA + 0x100, [0u8; 0x100])
            .write(WORLD + 0x1e000, &[0; 0x1000]);
        game.run(|| {
            let slot = WORLD + world_chr_man::player_ins() as u64;
            let show = |player: u64| write::<u64>(slot, player).unwrap();
            let protected =
                || crate::obj_refs::player().and_then(|mut player| player.is_no_damage());
            let state = GameState::default();
            set_flag(StateFlag::PlayerNoDamage, true).unwrap();
            state.update();

            show(PLAYER_INS);
            state.update();
            assert!(protected().unwrap());

            // Another character, which can't be written at first.
            show(0);
            state.update();
            player_forgets();
            show(PLAYER_INS);
            without_page(DATA, || state.update());
            assert!(!protected().unwrap());
            state.update();
            assert!(protected().unwrap());

            // The player wasn't found, and nothing loads again to look for it.
            PLAYER.clear();
            assert!(protected().is_err());
            state.update();
            assert!(protected().unwrap());
        });
    }

    #[test]
    fn a_warp_notices_the_player_it_loads() {
        const MENU: u64 = 0x5400_0000;
        const NEW_PLAYER: u64 = 0x5500_0000;
        let _turn = turn();
        let version = GameVersion::EldenRing(EldenRingVersion::Version2_7_2);
        let ([world, menu, flags], mut game) = FakeGame::new(version).run(|| {
            [
                BasePointer::WorldChrMan.u64_address(),
                BasePointer::MenuMan.u64_address(),
                CaveAddr::StateHandlerFlags.ptr().address,
            ]
        });
        game.put(world, WORLD)
            .put(menu, MENU)
            .put(flags, [0u8; 0x20])
            .write(MENU, &[0; 0x1000])
            .write(WORLD + 0x1e000, &[0; 0x1000]);
        game.run(|| {
            let show = |player: u64, is_faded: bool| {
                write::<u64>(WORLD + world_chr_man::player_ins() as u64, player).unwrap();
                let fade = if is_faded { u8::MAX } else { 0 };
                write::<u8>(MENU + menu_man::is_fading() as u64, fade).unwrap();
            };
            let player = || crate::obj_refs::player().map(|player| player.base.address);
            show(PLAYER_INS, false);
            GAME_STATE.update();
            assert_eq!(player().unwrap(), PLAYER_INS);

            let loads = async {
                for (is_loaded, is_faded) in [(None, true), (Some(NEW_PLAYER), true)] {
                    show(is_loaded.unwrap_or_default(), is_faded);
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                show(NEW_PLAYER, false);
                Ok(())
            };
            tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap()
                .block_on(async { tokio::try_join!(crate::travel::wait_for_arrival(), loads) })
                .unwrap();
            assert_eq!(player().unwrap(), NEW_PLAYER);
            show(0, false);
            GAME_STATE.update();
        });
    }

    #[test]
    fn a_target_is_gone_after_a_loading_screen() {
        let _turn = turn();
        let version = GameVersion::EldenRing(EldenRingVersion::Version2_7_2);
        let ([saved, handle], mut game) = FakeGame::new(version).run(|| {
            [CaveAddr::SavedTargetPointer, CaveAddr::SavedHandle].map(|at| at.ptr().address)
        });
        game.put(saved, PLAYER_INS).put(handle, 0x1234u64);
        game.run(|| {
            crate::obj_refs::TARGET.update();
            assert!(target().is_ok());
            GameState::default().on_unloaded();
            assert!(target().is_err());
            assert!(
                read_pointer(CaveAddr::SavedTargetPointer)
                    .unwrap()
                    .is_null()
            );
            // Its own handle couldn't be read, and an older one is not kept.
            assert!(read_pointer(CaveAddr::SavedHandle).unwrap().is_null());
        });
    }

    fn player_forgets() {
        write::<u8>(DATA + chr_ins::data_flags() as u64, 0).unwrap();
    }
}
