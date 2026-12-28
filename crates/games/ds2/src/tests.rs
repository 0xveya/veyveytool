//! Dark Souls II's pointers, flags and code patches against made-up game
//! memory, for the 32-bit original and the 64-bit Scholar.
use crate::{
    chr_ctrl::ChrCtrl,
    enemy,
    event::{
        DisableLoyceKnights, SkipIvoryKingGauntlet, StartEventLogger, get_event_flag,
        set_event_flag,
    },
    game_state::{self, StateFlag},
    is_player_loaded,
    offsets::{
        chr_ctrl::{self as chr, boss_operator_offsets, chr_ai_manipulator_offsets, stats_offsets},
        code_cave::CaveAddr,
        game_manager_imp::{self as manager, event_manager_offsets, game_data_manager_offsets},
        module_offsets::{BasePointer, Data, Function, Hook, Patch},
    },
    player::{self, NoDeath, Stat, Stats, player},
    resources::map_ids::MapId,
    target::{self, HealthPercentage, Kill, target},
    utility::{self, FastQuitout, NewGameCycle, Quitout},
    utils::{area_check, scholar_check},
};
use std::sync::{Mutex, PoisonError};
use veyveytool_game::command::{StatCommand, ToggleCommand, UnitCommand, ValueCommand};
use veyveytool_memory::{
    address::{Address, Pointer},
    attached::is_32,
    game_version::{DarkSouls2Version, DarkSouls2Version::*, GameVersion},
    sys::{read, write, write_address, write_bytes},
    testing::{FakeGame, hook_code, without_page},
};

const VERSIONS: [DarkSouls2Version; 6] = [
    Vanilla1_0_10,
    Vanilla1_0_11,
    Vanilla1_0_12,
    Scholar1_0_1,
    Scholar1_0_2,
    Scholar1_0_3,
];

// Where the made-up objects live, in reach of 32 bits.
const MANAGER: u64 = 0x2000_0000;
const GAME_DATA: u64 = 0x2001_0000;
const CLEAR_COUNT: u64 = 0x2002_0000;
const EVENTS: u64 = 0x2003_0000;
const FLAGS: u64 = 0x2004_0000;
const NODES: u64 = 0x2005_0000;
const BITS: u64 = 0x2006_0000;
const PLAYER: u64 = 0x3000_0000;
const ENEMY: u64 = 0x3100_0000;

/// Runs `f` against a game with nothing but its code: zeros, the cave
/// included. One at a time: the player, target and load state are process-wide.
fn play<R>(version: DarkSouls2Version, f: impl FnOnce() -> R) -> R {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let fake = FakeGame::new(GameVersion::DarkSouls2(version));
    let (code, mut fake) = fake.run(|| {
        [
            BasePointer::GameManagerImp.ptr(),
            Data::MapId.ptr(),
            Function::SetEvent.ptr(),
            Function::LevelUp.ptr() + 0x30u64,
            Function::ChrSetAction.ptr(),
            Hook::LockedTargetPointer.ptr(),
            Hook::PlayerNoDamage.ptr(),
            Hook::InfinitePoise.ptr(),
            Hook::CreditsSkip.ptr(),
            Hook::FasterMenu.ptr(),
            Hook::SetSharedFlag.ptr(),
            Hook::EventLog.ptr(),
            Hook::DisableAi.ptr(),
            Patch::InfiniteStamina.ptr(),
            Patch::InfiniteConsumables.ptr(),
            Patch::InfiniteDurability.ptr(),
            Patch::NoSoulGain.ptr(),
            Patch::NoHollowing.ptr(),
            Patch::NoSoulLoss.ptr(),
            Patch::PlayerHidden.ptr(),
            Patch::PlayerSilent.ptr(),
            Patch::MenuTransition.ptr(),
            Patch::NoRoll.ptr(),
            Patch::NoBackstep.ptr(),
            Patch::NoHit.ptr(),
            Patch::InfiniteCasts.ptr(),
            Patch::SoulMemory.ptr(),
            Patch::SoulMemorySecond.ptr(),
            Patch::AllNoAi.ptr(),
            Patch::HideCharacters.ptr(),
            Patch::HideMap.ptr(),
            Patch::DropRate.ptr(),
            Hook::DropCount.ptr(),
            Hook::DamageDealt.ptr(),
        ]
        .map(|pointer| pointer.address)
    });
    for at in code {
        fake.write(at - 0x10, &[0; 0x30]);
    }
    let (cave, mut fake) = fake.run(|| CaveAddr::SavedTargetPointer.ptr().address - 0x10);
    fake.write(cave, &[0; 0x5000]);
    for object in [
        MANAGER,
        GAME_DATA,
        CLEAR_COUNT,
        EVENTS,
        FLAGS,
        NODES,
        BITS,
        PLAYER,
        ENEMY,
    ] {
        fake.write(object, &[0; 0x8000]);
    }
    let run = || {
        crate::reset();
        crate::init();
        let out = f();
        target::target().ok();
        crate::reset();
        out
    };
    fake.run(run).0
}

fn point(at: impl Address, to: u64) {
    write_address(at, Pointer::from(to)).unwrap();
}

fn at(address: u64) -> Pointer {
    Pointer::from(address)
}

/// A character with `hp` of 1000 at `chr`, with stats, an id and an AI.
fn put_chr(chr: u64, id: i32, hp: i32) {
    point(at(chr) + chr::STATS_PTR, chr + 0x1000);
    point(at(chr) + chr::PARAMS_PTR, chr + 0x2000);
    point(at(chr) + chr::BOSS_OPERATOR, chr + 0x3000);
    let operator = at(chr + 0x3000);
    point(
        operator + boss_operator_offsets::CHR_AI_MANIPULATOR,
        chr + 0x4000,
    );
    let manipulator = at(chr + 0x4000);
    point(
        manipulator + chr_ai_manipulator_offsets::CHR_AI,
        chr + 0x5000,
    );
    write::<i32>(at(chr + 0x2000) + chr::CHR_ID, id).unwrap();
    write::<i32>(at(chr) + chr::HEALTH, hp).unwrap();
    write::<i32>(at(chr) + chr::MAX_HEALTH, 1000).unwrap();
}

/// A save is loaded: the player, the event manager and the new game cycle.
fn load() {
    put_chr(PLAYER, 1, 400);
    point(BasePointer::GameManagerImp, MANAGER);
    point(at(MANAGER) + manager::GAME_DATA_MANAGER, GAME_DATA);
    point(at(MANAGER) + manager::EVENT_MANAGER, EVENTS);
    point(at(MANAGER) + manager::PLAYER_CTRL, PLAYER);
    point(
        at(GAME_DATA) + game_data_manager_offsets::CLEARCOUNT_PTR,
        CLEAR_COUNT,
    );
    point(
        at(EVENTS) + event_manager_offsets::EVENT_FLAG_MANAGER,
        FLAGS,
    );
    crate::update();
}

fn unload() {
    point(at(MANAGER) + manager::PLAYER_CTRL, 0);
    crate::update();
}

#[test]
fn an_unreadable_menu_is_neither_open_nor_closed() {
    use crate::menu::is_menu_open;
    play(Scholar1_0_3, || {
        load();
        assert!(!is_menu_open().unwrap(), "nothing there");
        let chain = crate::offsets::game_manager_imp::fe_item_select_menu_chain();
        let objects = [MANAGER, NODES, BITS, FLAGS, ENEMY, EVENTS, PLAYER];
        for (pair, offset) in objects.windows(2).zip(chain.offsets) {
            point(at(pair[0]) + *offset, pair[1]);
        }
        assert!(is_menu_open().unwrap());
        assert!(without_page(BITS, is_menu_open).is_err());
        point(at(EVENTS) + chain.offsets[5], 0);
        assert!(is_menu_open().unwrap(), "it is still being made");
        point(at(ENEMY) + chain.offsets[4], 0);
        assert!(!is_menu_open().unwrap(), "closed");
    });
}

/// Code near every place a toggle changes.
fn code() -> Vec<u8> {
    let places = [
        Function::SetEvent.ptr(),
        Hook::LockedTargetPointer.ptr(),
        Hook::PlayerNoDamage.ptr(),
        Hook::InfinitePoise.ptr(),
        Hook::CreditsSkip.ptr(),
        Hook::SetSharedFlag.ptr(),
        Hook::EventLog.ptr(),
        Patch::InfiniteStamina.ptr(),
        Patch::InfiniteConsumables.ptr(),
        Patch::InfiniteDurability.ptr(),
        Patch::NoSoulGain.ptr(),
        Patch::NoHollowing.ptr(),
        Patch::NoSoulLoss.ptr(),
        Patch::PlayerHidden.ptr(),
        Patch::PlayerSilent.ptr(),
        Patch::NoRoll.ptr(),
        Patch::NoBackstep.ptr(),
    ];
    places
        .into_iter()
        .flat_map(|place| read::<[u8; 0x30]>(at(place.address - 0x10)).unwrap())
        .collect()
}

#[test]
fn every_code_change_can_be_undone() {
    let toggles: [&dyn ToggleCommand; 17] = [
        &target::SaveTargetHook,
        &player::NoDamage,
        &player::InfinitePoise,
        &player::InfiniteStamina,
        &player::InfiniteDurability,
        &player::InfiniteConsumables,
        &player::NoHollowing,
        &player::NoSoulLoss,
        &player::NoSoulGain,
        &player::Hidden,
        &player::Silent,
        &utility::SkipCredits,
        &utility::DisableRoll,
        &utility::DisableBackstep,
        &StartEventLogger,
        &SkipIvoryKingGauntlet,
        &DisableLoyceKnights,
    ];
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
fn hooks_give_back_the_instructions_they_run() {
    for version in VERSIONS {
        play(version, || {
            let hooks: [(&dyn ToggleCommand, Pointer, [usize; 2]); 6] = [
                (
                    &target::SaveTargetHook,
                    Hook::LockedTargetPointer.ptr(),
                    [6, 7],
                ),
                (&player::NoDamage, Hook::PlayerNoDamage.ptr(), [6, 6]),
                (&player::InfinitePoise, Hook::InfinitePoise.ptr(), [7, 6]),
                (&utility::SkipCredits, Hook::CreditsSkip.ptr(), [6, 7]),
                (&StartEventLogger, Hook::EventLog.ptr(), [5, 5]),
                (&DisableLoyceKnights, Hook::SetSharedFlag.ptr(), [7, 8]),
            ];
            for (toggle, site, [vanilla, scholar]) in hooks {
                let len = if is_32() { vanilla } else { scholar };
                toggle.set(false).unwrap();
                let original = read::<[u8; 8]>(site).unwrap();
                toggle.set(true).unwrap();
                let code = hook_code(site).unwrap();
                let runs = |code: &[u8]| code.windows(len).any(|run| run == &original[..len]);
                assert!(runs(&code), "{version}: {toggle}");
            }
        });
    }
}

#[test]
fn a_save_is_read_through_both_layouts() {
    for version in VERSIONS {
        play(version, || {
            assert!(!is_player_loaded() && player().is_err());
            assert!(Quitout.execute().is_err() && NewGameCycle.set(2).is_err());
            load();
            assert!(is_player_loaded(), "{version}");
            let stats = at(PLAYER + 0x1000);
            write(stats + stats_offsets::STATS, [11u16, 12, 13, 14, 15]).unwrap();
            write::<u32>(stats + stats_offsets::SOULS, 5000).unwrap();
            assert_eq!(Stats::read().unwrap().vigor, 11);
            assert_eq!(Stat::Strength.get().unwrap(), 15);
            assert_eq!(player::Souls.get().unwrap(), 5000);
            player::Souls.set(100).unwrap();
            assert_eq!(player::Souls.get().unwrap(), 100);
            assert_eq!(player::Health.get().unwrap(), 400);
            player::Health.set(5000).unwrap();
            assert_eq!(player::Health.get().unwrap(), 1000, "not above the most");
            NewGameCycle.set(3).unwrap();
            assert_eq!(NewGameCycle.get().unwrap(), 3);
            Quitout.execute().unwrap();
            let quit = at(MANAGER) + manager::QUITOUT;
            assert_eq!(read::<u8>(quit).unwrap(), 6);
            unload();
            assert!(!is_player_loaded() && player().is_err());
        });
    }
}

#[test]
fn a_level_that_could_not_be_taken_away_leaves_everything_as_it_was() {
    for version in VERSIONS {
        play(version, || {
            load();
            let stats = at(PLAYER + 0x1000);
            write(stats + stats_offsets::STATS, [20u16; 11]).unwrap();
            write::<i32>(stats + stats_offsets::SOUL_LEVEL, 50).unwrap();
            let check = Function::LevelUp.ptr() + if is_32() { 0x32u64 } else { 0x39 };
            write::<u8>(check, 0x84).unwrap();
            // Nothing runs the code of a made-up game.
            assert!(Stat::Vigor.set(10).is_err(), "{version}");
            assert_eq!(Stat::Vigor.get().unwrap(), 20, "{version}");
            assert_eq!(read::<u8>(check).unwrap(), 0x84, "{version}");
        });
    }
}

#[test]
fn no_death_is_set_again_after_a_loading_screen() {
    for version in [Vanilla1_0_12, Scholar1_0_3] {
        play(version, || {
            load();
            NoDeath.set(true).unwrap();
            crate::update();
            assert!(NoDeath.is().unwrap() && player().unwrap().is_no_death());
            unload();
            // The game makes a new character that can die.
            write::<i32>(at(PLAYER) + chr::MIN_HEALTH, -99999).unwrap();
            load();
            assert!(player().unwrap().is_no_death(), "{version}");
            NoDeath.set(false).unwrap();
            assert!(!player().unwrap().is_no_death());
        });
    }
}

#[test]
fn no_death_waits_for_a_save_but_says_when_it_fails() {
    play(Scholar1_0_3, || {
        NoDeath.set(true).unwrap();
        crate::update();
        load();
        assert!(player().unwrap().is_no_death(), "set in the title menu");
        point(at(MANAGER) + manager::PLAYER_CTRL, 0x10);
        crate::reset();
        assert!(NoDeath.set(false).is_err());
    });
}

#[test]
fn a_switch_a_load_could_not_restore_is_restored_later() {
    play(Scholar1_0_3, || {
        NoDeath.set(true).unwrap();
        crate::update();
        load();
        unload();
        write::<i32>(at(PLAYER) + chr::MIN_HEALTH, -99999).unwrap();
        // The character is there before it can be written.
        point(at(MANAGER) + manager::PLAYER_CTRL, PLAYER);
        without_page(PLAYER, crate::update);
        assert!(crate::is_player_loaded());
        assert!(!player().unwrap().is_no_death());
        crate::update();
        assert!(player().unwrap().is_no_death());
    });
}

#[test]
fn a_load_waits_for_the_switches_it_restores() {
    play(Scholar1_0_3, || {
        NoDeath.set(true).unwrap();
        crate::update();
        let flags = CaveAddr::StateHandlerFlags.ptr().address;
        without_page(flags, load);
        assert!(!crate::is_player_loaded());
        crate::update();
        assert!(player().unwrap().is_no_death() && crate::is_player_loaded());
    });
}

#[test]
fn a_fast_quitout_changes_the_menu_between_saves() {
    for version in VERSIONS {
        play(version, || {
            FastQuitout.set_hook(false).unwrap();
            let menu = || read::<[u8; 8]>(Hook::FasterMenu).unwrap();
            let original = menu();
            load();
            FastQuitout.set(true).unwrap();
            crate::update();
            assert!(game_state::is_flag(StateFlag::FastQuitout));
            assert_eq!(menu(), original, "not while playing");
            unload();
            assert!(FastQuitout.is_hook().unwrap() && menu() != original);
            load();
            FastQuitout.set(false).unwrap();
            unload();
            assert!(!FastQuitout.is_hook().unwrap(), "{version}");
            assert_eq!(menu(), original, "{version}");
        });
    }
}

#[test]
fn target_commands_act_on_the_locked_enemy() {
    for version in [Vanilla1_0_12, Scholar1_0_3] {
        play(version, || {
            load();
            assert!(target().is_err() && Kill.execute().is_err());
            put_chr(ENEMY, 1020, 250);
            point(CaveAddr::SavedTargetPointer, ENEMY);
            crate::update();
            assert_eq!(target().unwrap().chr_id().unwrap(), 1020);
            assert_eq!(HealthPercentage.get().unwrap(), 25.);
            HealthPercentage.set(50.).unwrap();
            assert_eq!(target().unwrap().get_hp().unwrap(), 500);
            Kill.execute().unwrap();
            assert_eq!(target().unwrap().get_hp().unwrap(), 0);
            assert_eq!(player().unwrap().get_hp().unwrap(), 400);

            // Freed memory with something else in it is no character.
            write::<i32>(at(ENEMY) + chr::MAX_HEALTH, -5).unwrap();
            crate::update();
            assert!(target().is_err());
            assert_eq!(read::<u32>(CaveAddr::SavedTargetPointer).unwrap(), 0);
        });
    }
}

#[test]
fn a_repeated_attack_comes_from_the_log_of_the_hook() {
    for version in [Vanilla1_0_12, Scholar1_0_3] {
        play(version, || {
            load();
            put_chr(ENEMY, 1020, 250);
            point(CaveAddr::SavedTargetPointer, ENEMY);
            crate::update();
            let nothing = target().unwrap().repeat_last_action(true);
            assert!(nothing.is_err(), "there is no attack yet");
            // Six entries of an AI and its attack, after how many were written.
            let log = CaveAddr::SavedActBuffer.ptr();
            write::<u64>(log + 4u64, ENEMY + 0x5000).unwrap();
            write::<i32>(log + 12u64, 3004).unwrap();
            write::<i32>(log, 1).unwrap();
            crate::update();
            let mut enemy = target().unwrap();
            assert_eq!(enemy.last_act(), Some(3004));
            assert!(!enemy.is_action_repeating().unwrap());
            enemy.repeat_last_action(true).unwrap();
            assert!(enemy.is_action_repeating().unwrap());
            assert_eq!(read::<i32>(CaveAddr::ForceActId).unwrap(), 3004);
            enemy.repeat_last_action(false).unwrap();
            assert!(!enemy.is_action_repeating().unwrap());
        });
    }
}

#[test]
fn ai_is_turned_off_per_enemy_for_the_last_twenty() {
    play(Scholar1_0_3, || {
        let ai = |i: u64| at(0x5000_0000 + i * 0x100);
        let is_off = |i| enemy::is_chr_ai_disabled(ai(i)).unwrap();
        enemy::set_disable_chr_ai(ai(0), true).unwrap();
        enemy::set_disable_chr_ai(ai(0), true).unwrap();
        enemy::set_disable_chr_ai(ai(0), false).unwrap();
        assert!(!is_off(0), "turned off twice, on once");

        for i in 0..21 {
            enemy::set_disable_chr_ai(ai(i), true).unwrap();
        }
        assert!(!is_off(0) && (1..21).all(is_off), "the oldest makes room");
        enemy::set_disable_chr_ai(ai(7), false).unwrap();
        assert!((1..21).all(|i| is_off(i) == (i != 7)));
        enemy::clear_disabled_targets().unwrap();
        assert!(!(0..21).any(is_off));
    });
}

/// A list of flags at `node`: `size` bytes of bits at `bits` for a group.
fn put_flags(node: u64, bits: u64, group: u32, size: u32, next: u64) {
    let word = if is_32() { 4 } else { 8 };
    point(at(node), bits);
    write::<u32>(at(node + word), size).unwrap();
    write::<u32>(at(node + word + 4), group).unwrap();
    point(at(node + word + 8), next);
}

#[test]
fn flags_are_found_in_the_list_of_their_group() {
    for version in [Vanilla1_0_12, Scholar1_0_3] {
        play(version, || {
            assert!(get_event_flag(100_972).is_err(), "no save, no flags");
            load();
            assert!(!get_event_flag(100_972).unwrap(), "no such group yet");
            // Groups 10 and 41 share a list.
            let (first, step) = if is_32() { (0x10, 4) } else { (0x20, 8) };
            let list = at(FLAGS + first + 10 * 0x89 % 0x1f * step);
            point(list, NODES);
            put_flags(NODES, BITS, 41, 1250, NODES + 0x100);
            put_flags(NODES + 0x100, BITS + 0x800, 10, 125, 0);
            // Flag 972 of the group is the fifth from the top of byte 121.
            write::<u8>(at(BITS + 0x800 + 121), 0b0000_1000).unwrap();
            assert!(get_event_flag(100_972).unwrap(), "{version}");
            assert!(!get_event_flag(100_971).unwrap() && !get_event_flag(100_973).unwrap());
            assert!(!get_event_flag(410_972).unwrap(), "the other group");
            assert!(!get_event_flag(101_000).unwrap(), "past the end");

            // The game changes the list while it's read.
            put_flags(NODES + 0x100, BITS, 72, 1250, NODES);
            assert!(!get_event_flag(100_972).unwrap());
        });
    }
}

#[test]
fn checks_name_what_is_missing() {
    play(Vanilla1_0_12, || {
        assert!(scholar_check().is_err());
        assert!(area_check(MapId::DarkChasmOfOld).is_err(), "no save");
        load();
        assert!(area_check(MapId::DarkChasmOfOld).is_err(), "elsewhere");
        write::<u32>(Data::MapId, MapId::DarkChasmOfOld as u32).unwrap();
        area_check(MapId::DarkChasmOfOld).unwrap();
    });
    play(Scholar1_0_3, || scholar_check().unwrap());
    assert!(set_event_flag(100_972, true).is_err(), "no game");
    assert!(NoDeath.set(true).is_err() && StartEventLogger.is().is_err());
}

#[test]
fn distance_is_between_two_characters() {
    play(Scholar1_0_3, || {
        write(at(PLAYER) + chr::COORDS, [1f32, 2., 3.]).unwrap();
        write(at(ENEMY) + chr::COORDS, [4f32, 2., 7.]).unwrap();
        let (mut player, mut enemy) = (ChrCtrl::new(at(PLAYER)), ChrCtrl::new(at(ENEMY)));
        assert_eq!(player.get_distance(&mut enemy).unwrap(), 5.);
        assert_eq!(enemy.facing().unwrap(), None, "no way at all");
        write(at(ENEMY) + chr::FORWARD, [0f32, 0., -1.]).unwrap();
        assert_eq!(enemy.facing().unwrap().map(f32::abs), Some(0.));
        assert_eq!(enemy.get_hp_pct().unwrap(), 0., "nothing of nothing");
        assert!(enemy.set_hp_pct(50.).is_err());
    });
}

/// The game's own code where the switches that check it change it.
fn put_code() -> [Pointer; 9] {
    let pick = |vanilla: &'static [u8], scholar: &'static [u8]| match is_32() {
        true => vanilla,
        false => scholar,
    };
    let places: [(Pointer, &[u8]); 9] = [
        (
            Patch::NoHit.ptr(),
            pick(&[0x83, 0x22, 0xfe], &[0x83, 0x20, 0xfe]),
        ),
        (
            Patch::InfiniteCasts.ptr(),
            pick(&[0x88, 0x43, 0x18], &[0x88, 0x4d, 0x20]),
        ),
        (
            Patch::SoulMemory.ptr(),
            pick(&[0x89, 0x81, 0xf0, 0, 0, 0], &[0x89, 0x81, 0xf4, 0, 0, 0]),
        ),
        (
            Patch::SoulMemorySecond.ptr(),
            pick(&[0x89, 0x91, 0xf8, 0, 0, 0], &[0x89, 0x81, 0xfc, 0, 0, 0]),
        ),
        (Patch::AllNoAi.ptr(), &[0x7f]),
        (Patch::HideCharacters.ptr(), &[0x74, 0x05]),
        (Patch::HideMap.ptr(), &[0x0f, 0x88]),
        (
            Patch::DropRate.ptr(),
            pick(&[0xf7, 0xf6], &[0x41, 0xf7, 0xf2]),
        ),
        (
            Hook::DamageDealt.ptr(),
            pick(
                &[0x53, 0x56, 0x8b, 0x75, 0x0c],
                &[0x0f, 0x29, 0x74, 0x24, 0x20],
            ),
        ),
    ];
    for (place, bytes) in places {
        write_bytes(place, bytes).unwrap();
    }
    places.map(|(place, _)| place)
}

#[test]
fn switches_only_change_code_they_know() {
    let toggles: [&dyn ToggleCommand; 8] = [
        &player::NoHit,
        &player::InfiniteCasts,
        &player::NoSoulMemoryGain,
        &player::OneShot,
        &utility::AllDisableAi,
        &utility::HideCharacters,
        &utility::HideMap,
        &utility::GuaranteedDrop,
    ];
    // Some of it was never looked up in 1.0.1.
    for version in VERSIONS.into_iter().filter(|v| *v != Scholar1_0_1) {
        play(version, || {
            for toggle in toggles {
                assert!(toggle.set(true).is_err(), "{version}: {toggle}");
            }
            let places = put_code();
            let code = || places.map(|place| read::<[u8; 8]>(place).unwrap());
            let original = code();
            for toggle in toggles {
                assert!(!toggle.is().unwrap(), "{version}: {toggle}");
                toggle.set(true).unwrap();
                crate::update();
                toggle.set(true).unwrap();
                assert!(toggle.is().unwrap(), "{version}: {toggle}");
                assert_ne!(code(), original, "{version}: {toggle}");
                toggle.set(false).unwrap();
                crate::update();
                assert!(!toggle.is().unwrap(), "{version}: {toggle}");
                assert_eq!(code(), original, "{version}: {toggle}");
            }
        });
    }
}

#[test]
fn health_keeps_its_hook_while_one_switch_needs_it() {
    for version in VERSIONS {
        play(version, || {
            player::NoDamage.set(false).unwrap();
            let site = || read::<[u8; 6]>(Hook::PlayerNoDamage).unwrap();
            let original = site();
            player::NoDamage.set(true).unwrap();
            target::NoDamage.set(true).unwrap();
            player::NoDamage.set(false).unwrap();
            assert!(!player::NoDamage.is().unwrap() && target::NoDamage.is().unwrap());
            assert_ne!(site(), original, "{version}");
            target::NoDamage.set(false).unwrap();
            assert_eq!(site(), original, "{version}");
        });
    }
}

#[test]
fn a_place_is_kept_with_its_area() {
    for version in [Vanilla1_0_12, Scholar1_0_3] {
        play(version, || {
            assert!(player::SavePosition.execute().is_err(), "no save");
            load();
            write::<u32>(Data::MapId, MapId::Majula as u32).unwrap();
            assert!(player::RestorePosition2.execute().is_err(), "nothing yet");
            point(at(PLAYER) + chr::POSITION_CTRL, NODES);
            write(at(PLAYER) + chr::COORDS, [1f32, 2., 3., 1.]).unwrap();
            write(at(PLAYER) + chr::FORWARD, [0f32, 0., -1., 0.]).unwrap();
            player::SavePosition2.execute().unwrap();
            player::RestorePosition2.execute().unwrap();
            let put = read::<[f32; 8]>(at(NODES)).unwrap();
            assert_eq!(put, [1., 2., 3., 1., 0., 0., -1., 0.], "{version}");
            let flags = at(NODES) + chr::position_ctrl_offsets::FLAGS;
            assert_eq!(read::<u8>(flags).unwrap(), 3);
            // Under a name it's kept as a warp has it, from another origin.
            write(at(PLAYER) + chr::WARP_COORDS, [11f32, 12., 13., 1.]).unwrap();
            write(
                at(PLAYER) + chr::ROTATION,
                [-1f32, 0., 0., 0., 0., 1., 0., 0.],
            )
            .unwrap();
            let mut here = player::here().unwrap();
            assert_eq!(here.at, [11., 12., 13.], "{version}");
            here.at[0] += 5.;
            here.angle = std::f32::consts::FRAC_PI_2;
            player::go_to(here).unwrap();
            let put = read::<[f32; 7]>(at(NODES)).unwrap();
            assert_eq!(put[..5], [6., 2., 3., 1., 1.], "{version}");
            assert!(put[6].abs() < 1e-6, "{version}");
            // Elsewhere it takes a warp, which a made-up game can't do.
            write::<u32>(Data::MapId, MapId::DarkChasmOfOld as u32).unwrap();
            write::<u8>(flags, 0).unwrap();
            assert!(player::RestorePosition2.execute().is_err());
            assert_eq!(read::<u8>(flags).unwrap(), 0);
        });
    }
}

#[test]
fn an_enemy_has_meters_and_a_speed() {
    for version in [Vanilla1_0_12, Scholar1_0_3] {
        play(version, || {
            load();
            put_chr(ENEMY, 1020, 250);
            point(CaveAddr::SavedTargetPointer, ENEMY);
            crate::update();
            let enemy = at(ENEMY);
            write(enemy + chr::POISON, [10f32, 0., 80., 20., 0., 90.]).unwrap();
            write(enemy + chr::TOXIC, [30f32, 0., 70.]).unwrap();
            let params = at(ENEMY + 0x2000) + chr::RESISTANCES;
            write(params, [20i32, 0, 50, 100, 100, 30]).unwrap();
            let [poison, toxic, bleed] = target().unwrap().resistances().unwrap();
            assert_eq!(
                (poison.current, poison.max, poison.immune),
                (10., 80., true)
            );
            assert_eq!((toxic.current, toxic.max, toxic.immune), (30., 70., true));
            assert_eq!((bleed.current, bleed.max, bleed.immune), (20., 90., false));
            let taken = target().unwrap().defenses().unwrap();
            assert_eq!(taken, [0.8, 1., 0.5, 0.], "{version}");
            target::Speed.set(0.5).unwrap();
            assert_eq!(target::Speed.get().unwrap(), 0.5);
            assert!(target::Speed.set(-1.).is_err());
        });
    }
}
