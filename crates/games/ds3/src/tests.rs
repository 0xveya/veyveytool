//! Dark Souls III's pointers and code patches against made-up game memory.
use crate::{
    chr_ins::{ChrIns, modules_offset},
    event::StartEventLogger,
    is_player_loaded,
    obj_refs::PLAYER,
    offsets::{
        code_cave::CaveAddr,
        module_offsets::{BasePointer, Data, Function, Hook, Patch},
    },
    player::{self, Souls},
    target::{Kill, SaveTargetHook, target},
    utility::{AccessFullShops, ClearCount, DisableCameraFollow, FpsCap, GameSpeed, Quitout},
    utils::dlc_check,
};
use std::sync::{Mutex, PoisonError};
use veyveytool_game::command::{ToggleCommand, UnitCommand, ValueCommand};
use veyveytool_memory::{
    address::{Address, Pointer},
    game_version::{DarkSouls3Version, DarkSouls3Version::*, GameVersion},
    sys::{read, write},
    testing::{FakeGame, hook_code},
};

/// One of every layout: characters changed with 1.12 and 1.13, and the DLCs
/// came with 1.08 and 1.11.
const VERSIONS: [DarkSouls3Version; 7] = [
    Version1_1_1,
    Version1_4_3,
    Version1_8_0,
    Version1_11_0,
    Version1_12_0,
    Version1_13_0,
    Version1_15_2,
];

// Where the made-up objects live.
const WORLD: u64 = 0x2_0000_0000;
const GAME_DATA: u64 = 0x2_0001_0000;
const PLAYER_DATA: u64 = 0x2_0002_0000;
const MENU: u64 = 0x2_0003_0000;
const FLIPPER: u64 = 0x2_0004_0000;
const DLC: u64 = 0x2_0005_0000;
const PLAYER_CHR: u64 = 0x3_0000_0000;
const ENEMY_CHR: u64 = 0x4_0000_0000;

/// Runs `f` against a game with nothing but its code: zeros, the cave
/// included. One at a time: the player, target and load state are process-wide.
fn play<R>(version: DarkSouls3Version, f: impl FnOnce() -> R) -> R {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let fake = FakeGame::new(GameVersion::DarkSouls3(version));
    let (code, mut fake) = fake.run(|| {
        [
            BasePointer::WorldChrManImp.ptr(),
            BasePointer::GameDataMan.ptr(),
            BasePointer::MenuMan.ptr(),
            BasePointer::SprjFlipperImp.ptr(),
            BasePointer::CsDlc.ptr(),
            Data::DebugFlags.ptr(),
            Function::SetEventFlag.ptr(),
            Hook::LockedTargetPointer.ptr(),
            Patch::GameSpeed.ptr(),
            Patch::CameraRotation.ptr(),
            Patch::FullShop.ptr(),
        ]
        .map(|pointer| pointer.address)
    });
    for at in code {
        fake.write(at, &[0; 0x20]);
    }
    let (cave, mut fake) = fake.run(|| CaveAddr::RunThreadAsm.ptr().address - 0x10);
    fake.write(cave, &[0; 0x5000]);
    for object in [
        WORLD,
        GAME_DATA,
        PLAYER_DATA,
        MENU,
        FLIPPER,
        DLC,
        PLAYER_CHR,
        ENEMY_CHR,
    ] {
        fake.write(object, &[0; 0x5000]);
    }
    let run = || {
        crate::reset();
        crate::init();
        let out = f();
        crate::reset();
        out
    };
    fake.run(run).0
}

fn point(at: impl Address, to: u64) {
    write::<u64>(at, to).unwrap();
}

fn at(address: u64) -> Pointer {
    Pointer::from(address)
}

/// A character with 150 of 600 HP; its id is four digits in UTF-16.
fn put_chr(chr: u64, id: &str) {
    let (modules, data, armor) = (chr + 0x3000, chr + 0x4000, chr + 0x4800);
    point(at(chr) + modules_offset(), modules);
    point(at(modules + 0x18), data);
    point(at(modules + 0x40), armor);
    write(at(data + 0xd8), [150i32, 600]).unwrap();
    let physics = chr + 0x4a00;
    point(at(modules + 0x68), physics);
    write(at(physics + 0x74), 0.5f32).unwrap();
    write(at(physics + 0x80), [1f32, 2., 3.]).unwrap();
    write(at(armor + 0x28), [20f32, 80., 0., 5.]).unwrap();
    for (i, digit) in (0u64..).zip(id.encode_utf16()) {
        write::<u16>(at(data + 0x132 + 2 * i), digit).unwrap();
    }
}

fn set_player(chr: u64) {
    point(at(WORLD + 0x80), chr);
    crate::update();
}

fn load() {
    put_chr(PLAYER_CHR, "0000");
    point(BasePointer::WorldChrManImp, WORLD);
    point(BasePointer::GameDataMan, GAME_DATA);
    point(at(GAME_DATA + 0x10), PLAYER_DATA);
    point(BasePointer::MenuMan, MENU);
    point(BasePointer::SprjFlipperImp, FLIPPER);
    set_player(PLAYER_CHR);
}

#[test]
fn every_code_change_can_be_undone() {
    let toggles: [&dyn ToggleCommand; 4] = [
        &SaveTargetHook,
        &StartEventLogger,
        &DisableCameraFollow,
        &AccessFullShops,
    ];
    let code = || {
        [
            Hook::LockedTargetPointer.ptr(),
            Function::SetEventFlag.ptr(),
            Patch::CameraRotation.ptr(),
            Patch::FullShop.ptr(),
        ]
        .map(|place| read::<[u8; 0x20]>(place).unwrap())
    };
    for version in VERSIONS {
        play(version, || {
            // Off writes the game's own instructions.
            for toggle in toggles {
                toggle.set(false).unwrap();
            }
            let original = code();
            for toggle in toggles {
                assert!(!toggle.is().unwrap(), "{version}: {toggle}");
                toggle.set(true).unwrap();
                assert!(toggle.is().unwrap(), "{version}: {toggle}");
                assert_ne!(code(), original, "{version}: {toggle}");
                toggle.toggle().unwrap();
                assert!(!toggle.is().unwrap(), "{version}: {toggle}");
                assert_eq!(code(), original, "{version}: {toggle}");
            }
        });
    }
}

#[test]
fn the_target_hook_gives_back_the_instruction_it_runs() {
    for version in VERSIONS {
        play(version, || {
            let site = Hook::LockedTargetPointer;
            SaveTargetHook.set(false).unwrap();
            let original = read::<[u8; 7]>(site).unwrap();
            SaveTargetHook.set(true).unwrap();
            let code = hook_code(site).unwrap();
            assert!(code.windows(7).any(|run| run == original), "{version}");
        });
    }
}

#[test]
fn debug_flags_are_one_byte_each() {
    let toggles: [(&dyn ToggleCommand, usize); 12] = [
        (&player::NoDeath, 0),
        (&player::OneShot, 1),
        (&player::InfiniteStamina, 2),
        (&player::InfiniteFp, 3),
        (&player::InfiniteArrows, 4),
        (&player::Hidden, 6),
        (&player::Silent, 7),
        (&player::AllNoDeath, 8),
        (&player::AllNoDamage, 9),
        (&player::AllNoAttack, 11),
        (&player::AllNoMove, 12),
        (&player::AllNoUpdate, 13),
    ];
    play(Version1_15_2, || {
        for (toggle, byte) in toggles {
            toggle.set(true).unwrap();
            let mut expected = [0u8; 16];
            expected[byte] = 1;
            assert_eq!(read::<[u8; 16]>(Data::DebugFlags).unwrap(), expected);
            assert!(toggle.is().unwrap(), "{toggle}");
            toggle.set(false).unwrap();
            assert!(!toggle.is().unwrap(), "{toggle}");
        }
    });
}

#[test]
fn a_target_is_gone_after_a_loading_screen() {
    play(DarkSouls3Version::Version1_15_2, || {
        load();
        put_chr(ENEMY_CHR, "1240");
        point(CaveAddr::SavedTargetPointer, ENEMY_CHR);
        crate::update();
        assert!(crate::obj_refs::target().is_ok());
        set_player(0);
        assert_eq!(read::<u64>(CaveAddr::SavedTargetPointer).unwrap(), 0);
        set_player(PLAYER_CHR);
        assert!(crate::obj_refs::target().is_err());
    });
}

#[test]
fn nothing_is_called_without_a_character() {
    play(DarkSouls3Version::Version1_15_2, || {
        let refused = |result: anyhow::Result<()>| {
            assert_eq!(result.unwrap_err().to_string(), "Player not loaded");
        };
        let mut request = crate::item::ItemSpawnRequest {
            item: crate::resources::items::ITEMS[0],
            quantity: 0,
            upgrade: 0,
            infusion: crate::resources::items::infusions::Infusion::Normal,
        };
        refused(request.spawn());
        refused(crate::event::UnlockMidir.execute());
        refused(crate::resources::talk_commands::MENUS[0].execute());
        refused(crate::resources::bonfires::BONFIRES[0].warp());
        request.clamp_values();
        assert_eq!(request.quantity, 1);
    });
}

#[test]
fn a_save_is_read_and_changed_through_its_pointers() {
    for version in VERSIONS {
        play(version, || {
            assert!(!is_player_loaded() && PLAYER.obj().is_err());
            assert!(Souls.get().is_err() && Quitout.execute().is_err());
            load();
            assert!(is_player_loaded(), "{version}");
            assert_eq!(PLAYER.obj().unwrap().get_hp().unwrap(), 150);
            write(at(PLAYER_DATA + 0x74), [500u32, 9000]).unwrap();
            let souls = || read::<[u32; 2]>(at(PLAYER_DATA + 0x74)).unwrap();
            Souls.set(700).unwrap();
            assert_eq!(souls(), [700, 9200], "all ever found grow along");
            Souls.set(10).unwrap();
            assert_eq!(souls(), [10, 9200], "spending keeps them");
            ClearCount.set(4).unwrap();
            assert_eq!(ClearCount.get().unwrap(), 4);
            Quitout.execute().unwrap();
            assert_eq!(read::<u8>(at(MENU + 0x250)).unwrap(), 1);
            set_player(0);
            assert!(!is_player_loaded() && PLAYER.obj().is_err());
        });
    }
}

#[test]
fn the_frame_rate_is_60_until_it_is_unlocked() {
    play(Version1_15_2, || {
        load();
        write::<f32>(at(FLIPPER + 0x354), 30.).unwrap();
        assert_eq!(FpsCap.get().unwrap(), 60.);
        FpsCap.set(144.).unwrap();
        assert_eq!(FpsCap.get().unwrap(), 144.);
        GameSpeed.set(0.5).unwrap();
        for bad in [-1., f32::NAN, f32::INFINITY] {
            assert!(GameSpeed.set(bad).is_err() && FpsCap.set(bad).is_err());
        }
        assert!(FpsCap.set(0.).is_err());
        assert_eq!(GameSpeed.get().unwrap(), 0.5);
        assert_eq!(FpsCap.get().unwrap(), 144.);
    });
}

#[test]
fn target_commands_act_on_the_locked_enemy() {
    for version in VERSIONS {
        play(version, || {
            load();
            assert!(target().is_err() && Kill.execute().is_err());
            put_chr(ENEMY_CHR, "1000");
            point(CaveAddr::SavedTargetPointer, ENEMY_CHR);
            crate::update();
            {
                let mut enemy = target().unwrap();
                assert_eq!(enemy.name_from_chr_id(), "Invisible");
                assert_eq!(enemy.get_max_hp().unwrap(), 600);
                let poise = enemy.poise().unwrap();
                assert_eq!((poise.current, poise.max, poise.timer), (20., 80., 5.));
                assert_eq!(enemy.chr_id().unwrap(), 1000);
                assert_eq!(enemy.place().unwrap(), ([1., 2., 3.], 0.5));
            }
            Kill.execute().unwrap();
            assert_eq!(target().unwrap().get_hp().unwrap(), 0, "{version}");
            assert_eq!(PLAYER.obj().unwrap().get_hp().unwrap(), 150);
        });
    }
}

#[test]
fn an_unloading_character_is_an_error() {
    play(Version1_15_2, || {
        let mut chr = ChrIns::new(at(ENEMY_CHR));
        assert!(chr.get_hp().is_err() && chr.kill().is_err());
        assert!(chr.poise().is_err());
        assert_eq!(chr.name_from_chr_id(), "");
    });
}

#[test]
fn places_of_a_dlc_need_that_dlc() {
    play(Version1_7_0, || {
        dlc_check(0).unwrap();
        let error = dlc_check(1).unwrap_err().to_string();
        assert_eq!(error, "Requires version 1.08 or above");
    });
    play(Version1_15_2, || {
        point(BasePointer::CsDlc, DLC);
        write(at(DLC + 0x11), [1u8, 0]).unwrap();
        dlc_check(1).unwrap();
        let error = dlc_check(2).unwrap_err().to_string();
        assert_eq!(error, "Requires The Ringed City");
        write(at(DLC + 0x11), [0u8, 1]).unwrap();
        dlc_check(2).unwrap();
        assert!(dlc_check(1).is_err() && dlc_check(3).is_err());
    });
}

#[test]
fn what_cannot_be_read_neither_loads_nor_unloads() {
    use crate::game_state::{is_loaded, loaded};
    const FREED: u64 = 0x7_0000_0000;
    play(Version1_15_2, || {
        load();
        assert!(is_player_loaded() && matches!(loaded(), Ok(true)));
        point(BasePointer::WorldChrManImp, FREED);
        crate::update();
        assert!(loaded().is_err() && !is_loaded());
        assert!(is_player_loaded(), "nothing said the player left");
        point(BasePointer::WorldChrManImp, 0);
        crate::update();
        assert!(matches!(loaded(), Ok(false)) && !is_player_loaded());
    });
}
