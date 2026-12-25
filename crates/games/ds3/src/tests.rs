//! Dark Souls III's pointers and code patches against made-up game memory.
use crate::{
    chr_ins::{ChrIns, modules_offset},
    chr_ins::{Flag, Resistance},
    debug_draw::{self, DrawHitboxes},
    event::{DisableEvents, StartEventLogger, get_event_flag},
    is_player_loaded,
    obj_refs::PLAYER,
    offsets::{
        code_cave::CaveAddr,
        module_offsets::{BasePointer, Data, Function, Hook, Patch},
    },
    player::{self, Souls, Stat},
    target::{self, Kill, SaveTargetHook, target},
    utility::{self, AccessFullShops, ClearCount, DisableCameraFollow, FpsCap, GameSpeed, Quitout},
    utils::dlc_check,
};
use std::sync::{Mutex, PoisonError};
use veyveytool_game::command::{StatCommand, ToggleCommand, UnitCommand, ValueCommand};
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
const FLAGS: u64 = 0x2_0006_0000;
const AREAS: u64 = 0x2_0007_0000;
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
            BasePointer::EventFlagMan.ptr(),
            BasePointer::FieldArea.ptr(),
            Data::DebugFlags.ptr(),
            Function::SetEventFlag.ptr(),
            Hook::LockedTargetPointer.ptr(),
            Patch::GameSpeed.ptr(),
            Patch::CameraRotation.ptr(),
            Patch::FullShop.ptr(),
            Hook::ItemLotBase.ptr(),
            Hook::UpdateAi.ptr(),
            Patch::InfiniteDurability.ptr(),
            Patch::NoRoll.ptr(),
            Patch::DbgDrawFlag.ptr(),
            Patch::IsWorldPaused.ptr(),
            BasePointer::DamageMan.ptr(),
            BasePointer::SprjDbgEvent.ptr(),
            Data::HitFlags.ptr(),
            Data::GroupMask.ptr(),
            Data::AiTargetingFlags.ptr(),
            Data::DrawNavigationPath.ptr(),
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
        AREAS,
        PLAYER_CHR,
        ENEMY_CHR,
    ] {
        fake.write(object, &[0; 0x5000]);
    }
    fake.write(FLAGS, &[0; 0xa000]);
    for chr in [PLAYER_CHR, ENEMY_CHR] {
        for part in 0x20..0x29 {
            fake.write(chr + part * 0x1_0000, &[0; 0xc000]);
        }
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

/// A character with 150 of 600 HP in m30_01; its id is four digits in UTF-16.
fn put_chr(chr: u64, id: &str) {
    let (com, think, npc) = (chr + 0x20_0000, chr + 0x21_0000, chr + 0x22_0000);
    let (behavior, resist, act) = (chr + 0x23_0000, chr + 0x24_0000, chr + 0x25_0000);
    let (parts, block) = (chr + 0x26_0000, chr + 0x27_0000);
    point(at(chr + 0x58), com);
    point(at(com + 0x320), think);
    point(at(think + 0x20), npc);
    point(at(chr + 0x1ac8), parts);
    point(at(parts + 0x18), block);
    write::<u32>(at(block + 0x4e8), 0x1e01_0000).unwrap();
    let (modules, data, armor) = (chr + 0x3000, chr + 0x4000, chr + 0x4800);
    point(at(chr) + modules_offset(), modules);
    point(at(modules + 0x18), data);
    point(at(modules + 0x40), armor);
    write(at(data + 0xd8), [150i32, 600]).unwrap();
    point(at(modules + 0x10), act);
    point(at(modules + 0x20), resist);
    point(at(modules + 0x28), behavior);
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

/// The game's code where the switches are, as 1.15.2 has it.
fn put_code() {
    let code: [(Pointer, &[u8]); 6] = [
        (Hook::ItemLotBase.ptr(), &[0x45, 0x0f, 0xb7, 0x41, 0x40]),
        (Hook::UpdateAi.ptr(), &[0x48, 0x89, 0x5c, 0x24, 0x08]),
        (Patch::InfiniteDurability.ptr(), &[0x0f, 0x85, 0x9c]),
        (
            Patch::NoRoll.ptr(),
            &[
                0xc6, 0x83, 0x10, 4, 0, 0, 1, 0xf3, 0x0f, 0x11, 0x83, 0x0c, 4, 0, 0, 0xc6, 0x83,
                0x11, 4, 0, 0, 1,
            ],
        ),
        (Patch::DbgDrawFlag.ptr(), &[0x80, 0x78, 0x65, 0]),
        (Patch::IsWorldPaused.ptr(), &[0x80, 0xbb, 0x98, 0, 0, 0, 0]),
    ];
    for (place, bytes) in code {
        veyveytool_memory::sys::write_bytes(place, bytes).unwrap();
    }
}

const SWITCHES: [&dyn ToggleCommand; 6] = [
    &player::InfiniteDurability,
    &utility::DisableRoll,
    &utility::GuaranteedDrop,
    &utility::FreezeWorld,
    &target::DisableAiExceptTarget,
    &debug_draw::DrawLowHit,
];

#[test]
fn switches_only_change_code_they_know() {
    let code = || {
        [
            Hook::ItemLotBase.ptr(),
            Hook::UpdateAi.ptr(),
            Patch::InfiniteDurability.ptr(),
            Patch::NoRoll.ptr(),
            Patch::DbgDrawFlag.ptr(),
            Patch::IsWorldPaused.ptr(),
        ]
        .map(|place| read::<[u8; 0x20]>(place).unwrap())
    };
    for version in VERSIONS.into_iter().filter(|v| *v > Version1_3_1) {
        play(version, || {
            for toggle in SWITCHES {
                assert!(toggle.set(true).is_err(), "{version}: {toggle}");
            }
            put_code();
            write(Data::HitFlags, [0u8; 4]).unwrap();
            let original = code();
            for toggle in SWITCHES {
                assert!(!toggle.is().unwrap(), "{version}: {toggle}");
                toggle.set(true).unwrap();
                assert!(toggle.is().unwrap(), "{version}: {toggle}");
                assert_ne!(code(), original, "{version}: {toggle}");
                toggle.set(false).unwrap();
                assert!(!toggle.is().unwrap(), "{version}: {toggle}");
                assert_eq!(code(), original, "{version}: {toggle}");
            }
        });
    }
    play(Version1_1_1, || {
        for toggle in SWITCHES {
            let error = toggle.set(true).unwrap_err().to_string();
            assert!(error.ends_with("unavailable for this game version"));
        }
    });
}

#[test]
fn drawing_stays_on_as_long_as_something_needs_it() {
    play(Version1_15_2, || {
        put_code();
        let drawing = || read::<u8>(Patch::DbgDrawFlag.ptr() + 3u64).unwrap() == 1;
        // Nothing to draw with before the game made it.
        assert!(DrawHitboxes.set(true).is_err());
        point(BasePointer::DamageMan, FLIPPER);
        point(BasePointer::SprjDbgEvent, DLC);
        DrawHitboxes.set(true).unwrap();
        debug_draw::AllTargetingView.set(true).unwrap();
        assert_eq!(read::<u8>(at(FLIPPER + 0x30)).unwrap(), 1);
        let targeting = Data::AiTargetingFlags.ptr() + 4u64;
        assert_eq!(read::<[u8; 2]>(targeting).unwrap(), [1, 1]);
        assert!(drawing());
        DrawHitboxes.set(false).unwrap();
        assert!(drawing());
        debug_draw::AllTargetingView.set(false).unwrap();
        assert!(!drawing());
        DisableEvents.set(true).unwrap();
        assert_eq!(read::<u8>(at(DLC + 0xd4)).unwrap(), 1);
    });
}

#[test]
fn what_is_hidden_is_not_shown() {
    play(Version1_15_2, || {
        write(Data::GroupMask, [1u8; 4]).unwrap();
        utility::HideCharacters.set(true).unwrap();
        utility::HideMap.set(true).unwrap();
        assert_eq!(read::<[u8; 4]>(Data::GroupMask).unwrap(), [0, 1, 0, 1]);
        assert!(utility::HideMap.is().unwrap() && !utility::HideEffects.is().unwrap());
        utility::HideMap.set(false).unwrap();
        assert_eq!(read::<[u8; 4]>(Data::GroupMask).unwrap(), [1, 1, 0, 1]);
    });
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
        refused(player::Rest.execute());
        refused(player::Ember.execute());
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

#[test]
fn switches_come_back_after_a_loading_screen() {
    let toggles: [&dyn ToggleCommand; 4] = [
        &player::NoDamage,
        &player::NoHit,
        &player::InfinitePoise,
        &player::InfiniteConsumables,
    ];
    for version in VERSIONS {
        play(version, || {
            load();
            let on = |chr: u64| {
                let mut chr = ChrIns::new(at(chr));
                [
                    chr.is_no_damage().unwrap(),
                    chr.flag(Flag::NoHit).unwrap(),
                    chr.is_infinite_poise().unwrap(),
                    chr.flag(Flag::InfiniteConsumables).unwrap(),
                ]
            };
            for (i, toggle) in toggles.iter().enumerate() {
                toggle.set(true).unwrap();
                assert!(toggle.is().unwrap());
                let expected: Vec<_> = (0..4).map(|n| n <= i).collect();
                assert_eq!(on(PLAYER_CHR), *expected, "{version}: {toggle}");
            }
            // The next save loads another character.
            set_player(0);
            put_chr(ENEMY_CHR, "0000");
            set_player(ENEMY_CHR);
            assert_eq!(on(ENEMY_CHR), [true; 4], "{version}");
            for toggle in toggles {
                toggle.set(false).unwrap();
            }
            assert_eq!(on(ENEMY_CHR), [false; 4], "{version}");
        });
    }
}

#[test]
fn stats_take_the_level_along() {
    play(Version1_15_2, || {
        load();
        write(at(PLAYER_DATA + 0x44), [10u32; 8]).unwrap();
        write(at(PLAYER_DATA + 0x6c), [10u32, 10, 500, 9000]).unwrap();
        let data = || read::<[u32; 4]>(at(PLAYER_DATA + 0x6c)).unwrap();
        Stat::Vigor.set(12).unwrap();
        assert_eq!(Stat::Vigor.get().unwrap(), 12);
        assert_eq!(data(), [10, 12, 500, 9000 + 829 + 847]);
        Stat::Vitality.set(9).unwrap();
        assert_eq!(
            data(),
            [9, 11, 500, 9000 + 829 + 847],
            "nothing is paid back"
        );
        Stat::Luck.set(4000).unwrap();
        assert_eq!(Stat::Luck.get().unwrap(), 99);
        assert_eq!(data()[1], 100);
    });
}

#[test]
fn a_position_is_only_restored_in_its_own_area() {
    play(Version1_15_2, || {
        load();
        assert!(player::RestorePosition2.execute().is_err());
        player::SavePosition.execute().unwrap();
        let physics = PLAYER_CHR + 0x4a00;
        write(at(physics + 0x80), [50f32, 60., 70.]).unwrap();
        write(at(physics + 0x74), 2f32).unwrap();
        player::RestorePosition.execute().unwrap();
        assert_eq!(
            player::position().unwrap(),
            (0x1e01_0000, [1., 2., 3.], 0.5)
        );
        write::<u32>(at(PLAYER_CHR + 0x27_0000 + 0x4e8), 0x1f00_0000).unwrap();
        let error = player::RestorePosition.execute().unwrap_err();
        assert_eq!(error.to_string(), "This position is in another area");
    });
}

#[test]
fn an_enemy_can_be_read_and_told_what_to_do() {
    for version in VERSIONS {
        play(version, || {
            load();
            put_chr(ENEMY_CHR, "1240");
            point(CaveAddr::SavedTargetPointer, ENEMY_CHR);
            crate::update();
            let part = |part: u64| ENEMY_CHR + part * 0x1_0000;
            let (think, npc, resist, act) = (part(0x21), part(0x22), part(0x24), part(0x25));

            assert!(target::RepeatLastAction.set(true).is_err(), "nothing yet");
            write::<u8>(at(think + 0xb682), 7).unwrap();
            target::RepeatLastAction.set(true).unwrap();
            assert_eq!(target().unwrap().repeating_act().unwrap(), Some(7));
            target().unwrap().repeat_act(12).unwrap();
            assert_eq!(read::<[u8; 2]>(at(think + 0xb681)).unwrap(), [12, 7]);
            target::RepeatLastAction.set(false).unwrap();
            assert!(!target::RepeatLastAction.is().unwrap());

            let toggles: [&dyn ToggleCommand; 5] = [
                &target::NoDamage,
                &target::NoStagger,
                &target::DisableAi,
                &target::NoAttack,
                &target::NoMove,
            ];
            for toggle in toggles {
                assert!(!toggle.is().unwrap());
                toggle.set(true).unwrap();
                assert!(toggle.is().unwrap(), "{version}: {toggle}");
            }
            assert!(!PLAYER.obj().unwrap().is_no_damage().unwrap());
            for toggle in toggles {
                toggle.set(false).unwrap();
            }
            target::Speed.set(0.5).unwrap();
            assert_eq!(target::Speed.get().unwrap(), 0.5);
            assert!(target::Speed.set(-1.).is_err());
            target::HealthPercentage.set(50.).unwrap();
            assert_eq!(target::Health.get().unwrap(), 300);

            write::<i32>(at(act + 0xd0), 3004).unwrap();
            write(at(npc + 0x60), [0i32, 30010]).unwrap();
            write(at(npc + 0x19c), [1f32, 0.9, 1.1, 1., 0.5, 0.6, 0.7, 0.8]).unwrap();
            write(at(resist + 0x10), [5i32, 6, 7, 0, 8, 100, 200, 300, 0, 400]).unwrap();
            let mut enemy = target().unwrap();
            assert_eq!(enemy.animation().unwrap(), 3004);
            assert_eq!(enemy.defenses().unwrap()[7], 0.8);
            let meter = |current, max, immune| Resistance {
                current,
                max,
                immune,
            };
            assert_eq!(
                enemy.resistances().unwrap(),
                [
                    meter(5, 100, false),
                    meter(6, 200, true),
                    meter(7, 300, false),
                    meter(8, 400, false)
                ]
            );
            let (effects, effect) = (part(0x28), part(0x28) + 0x100);
            point(at(ENEMY_CHR + 0x11c8), effects);
            point(at(effects + 0x8), effect);
            write(at(effect), [1.5f32, 3.]).unwrap();
            write::<u32>(at(effect + 0x60), 5020).unwrap();
            let effects = enemy.active_effects().unwrap();
            assert_eq!((effects.len(), effects[0].id), (1, 5020));
            assert_eq!((effects[0].time_left, effects[0].duration), (1.5, 3.));
        });
    }
}

/// Flags as the game keeps them: m30_00 is the third group, m30_01 the fifth.
fn put_flags() {
    point(BasePointer::EventFlagMan, FLAGS);
    let (kinds, groups, bits) = (FLAGS + 0x1000, FLAGS + 0x2000, FLAGS + 0x6000);
    point(at(FLAGS + 0x218), kinds);
    for digit in 0..2 {
        point(at(kinds + digit * 0x18), groups + digit * 0x1000);
        for group in 0..6 {
            for thousand in 0..10 {
                let place = groups + digit * 0x1000 + group * 0xa8 + thousand * 0x10;
                let index = (digit * 6 + group) * 10 + thousand;
                point(at(place), bits + index * 0x80);
            }
        }
    }
    let (worlds, list, blocks) = (AREAS + 0x100, AREAS + 0x200, AREAS + 0x400);
    point(BasePointer::FieldArea, AREAS);
    point(at(AREAS + 0x10), worlds);
    write(at(worlds + 0x8), 2u32).unwrap();
    point(at(worlds + 0x10), list);
    write(at(list + 0xb), 31u8).unwrap();
    write(at(list + 0x38 + 0xb), 30u8).unwrap();
    write(at(list + 0x38 + 0x20), 2u32).unwrap();
    point(at(list + 0x38 + 0x28), blocks);
    for (i, (id, group)) in (0u64..).zip([(0x1e00_0000u32, 2u32), (0x1e01_0000, 4)]) {
        write(at(blocks + i * 0x70 + 0x8), id).unwrap();
        write(at(blocks + i * 0x70 + 0x20), group).unwrap();
    }
    crate::update();
}

#[test]
fn flags_are_read_where_the_game_looks() {
    // Digit of the ten millions, group, thousand, word and the word's bit.
    let place = |digit: u64, group: u64, thousand: u64, bit: u64| {
        let index = (digit * 6 + group) * 10 + thousand;
        at(FLAGS + 0x6000 + index * 0x80 + bit / 32 * 4)
    };
    play(Version1_15_2, || {
        load();
        put_flags();
        for (flag, digit, group, thousand) in [
            (13_000_800, 1, 3, 0),
            (13_010_800, 1, 5, 0),
            (9_301, 0, 0, 9),
            (6_301, 0, 0, 6),
        ] {
            let bit = u64::from(flag % 1000);
            assert!(!get_event_flag(flag).unwrap());
            let word = place(digit, group, thousand, bit);
            write::<u32>(word, 1 << (31 - bit % 32)).unwrap();
            assert!(get_event_flag(flag).unwrap(), "{flag}");
            assert!(!get_event_flag(flag + 1).unwrap(), "{flag}");
            write::<u32>(word, 0).unwrap();
        }
        assert!(
            !get_event_flag(13_100_800).unwrap(),
            "its blocks aren't there"
        );
    });
    play(Version1_1_1, || {
        load();
        assert!(get_event_flag(13_000_800).is_err());
    });
}

#[test]
fn every_boss_has_its_own_death_flag() {
    let bosses = crate::resources::bosses::BOSSES;
    let mut flags: Vec<_> = bosses.iter().map(|boss| boss.death_flag).collect();
    flags.sort_unstable();
    flags.dedup();
    assert_eq!(flags.len(), bosses.len());
    for boss in bosses {
        // Its bonfire's map is in the flag; Midir's is one block up.
        let (area, of_flag) = (boss.bonfire_id / 100_000, boss.death_flag / 100_000 - 100);
        assert_eq!(area, of_flag, "{}", boss.name);
    }
}

#[test]
fn a_bonfires_flag_is_of_its_own_map() {
    for bonfire in crate::resources::bonfires::BONFIRES {
        let Some(flag) = bonfire.flag else {
            continue;
        };
        let (area, of_flag) = (bonfire.bonfire_id / 10_000, flag / 10_000 - 1000);
        assert_eq!(area, of_flag, "{}", bonfire.name);
    }
}
