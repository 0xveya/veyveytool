//! Bloodborne's pointers, flags and commands against made-up game memory.
use crate::{
    chr_ins::ChrIns,
    event::{NightTime, get_event_flag, set_event_flag},
    game_state::GAME_STATE,
    is_player_loaded,
    obj_refs::{player, target},
    player::{
        AllNoDamage, BloodEchoes, EnablePlayerReload, Health, Insight, NoDeath, Stat,
        player_game_data,
    },
    resources::bosses::Boss,
    target::{HealthPercentage, Kill, RepeatLastAction},
    utility::{ClearCount, Quitout},
};
use std::sync::{Mutex, PoisonError};
use veyveytool_game::command::{StatCommand, ToggleCommand, UnitCommand, ValueCommand};
use veyveytool_memory::{
    address::Pointer,
    game_version::{BloodborneVersion, DarkSouls3Version, GameVersion},
    testing::{FakeGame, reattach},
};

const MODULE: u64 = 0x1_4000_0000;
// Static addresses of version 1.09.
const WORLD_CHR_MAN: u64 = MODULE + 0x553e878;
const CHR_DBG_FLAGS: u64 = MODULE + 0x553e888;
const GAME_DATA_MAN: u64 = MODULE + 0x553b130;
const EVENT_FLAG_MAN: u64 = MODULE + 0x553b100;
const GAME_MAN: u64 = MODULE + 0x5556678;
const NO_DEATH_HOOK: u64 = MODULE + 0x1a0d470;
const TRAMPOLINE_HOOK: u64 = MODULE + 0x2018d21;
const HOOK_CAVE: u64 = MODULE + 0x3b195d2;
const CAVE: u64 = MODULE + 0x3b23c96;
const SAVED_TARGET: u64 = CAVE + 0x400;
const LEVEL_UP: u64 = CAVE + 0x428;

// Where the made-up objects live.
const WORLD: u64 = 0x2_0000_0000;
const GAME_DATA: u64 = 0x2_0001_0000;
const STATS: u64 = 0x2_0002_0000;
const GAME: u64 = 0x2_0003_0000;
const FLAGS: u64 = 0x2_0004_0000;
const FLAG_ROWS: u64 = 0x2_0005_0000;
const PLAYER_CHR: u64 = 0x3_0000_0000;
const ENEMY_CHR: u64 = 0x4_0000_0000;

const NO_DEATH_CODE: [u8; 6] = [0x44, 0x8b, 0x47, 0x08, 0x85, 0xf6];

fn game() -> FakeGame {
    FakeGame::new(GameVersion::Bloodborne(BloodborneVersion::Version1_09))
}

/// Runs `f` against `game`. One at a time: the player, target and load state
/// are process-wide.
fn play<R>(game: FakeGame, f: impl FnOnce() -> R) -> (R, FakeGame) {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    game.run(|| {
        crate::init();
        crate::reset();
        f()
    })
}

/// A character at `chr` with `hp` of `max`, doing animation 3000 and last
/// act 7.
fn put_chr(game: &mut FakeGame, chr: u64, id: u32, hp: i32, max: i32) {
    let (modules, time_act, data) = (chr + 0x1000, chr + 0x2000, chr + 0x3000);
    let (manipulator, ai) = (chr + 0x4000, chr + 0x5000);
    game.put(chr + 0x74, id)
        .put(chr + 0x3b0, modules)
        .put(modules + 0x18, time_act)
        .put(modules + 0x20, data)
        .put(time_act + 0xcc, 3000u16)
        .put(data + 0xf8, hp)
        .put(data + 0xfc, max)
        .put(chr + 0x60, manipulator)
        .put(manipulator + 0xb0, ai)
        .put(ai + 0xa61, [0u8, 7]);
}

/// A loaded save: the player with 400 of 500 HP and level 30 stats.
fn loaded() -> FakeGame {
    let mut game = game();
    game.put(WORLD_CHR_MAN, WORLD)
        .put(WORLD + 0x60, PLAYER_CHR)
        .put(GAME_DATA_MAN, GAME_DATA)
        .put(GAME_DATA + 0x8, STATS)
        .put(GAME_DATA + 0x68, 2u32)
        .put(GAME_MAN, GAME)
        .put(GAME, [0u8; 16])
        .put(SAVED_TARGET, 0u64);
    for (offset, value) in [
        (0x40, 21u32),
        (0x48, 12),
        (0x58, 13),
        (0x60, 14),
        (0x68, 5),
        (0x70, 6),
        (0x84, 9),
        (0x90, 30),
        (0x94, 12345),
    ] {
        game.put(STATS + offset, value);
    }
    put_chr(&mut game, PLAYER_CHR, 0, 400, 500);
    game
}

fn read<const N: usize>(game: &FakeGame, address: u64) -> [u8; N] {
    game.bytes(address, N).unwrap().try_into().unwrap()
}

#[test]
fn the_save_is_read_through_the_game_data_chain() {
    play(loaded(), || {
        assert!(is_player_loaded());
        let data = player_game_data().unwrap();
        let stats = [
            data.vitality,
            data.endurance,
            data.strength,
            data.skill,
            data.bloodtinge,
            data.arcane,
        ];
        assert_eq!(stats, [21, 12, 13, 14, 5, 6]);
        let (level, souls, insight) = (data.level, data.souls, data.insight);
        assert_eq!((level, souls, insight), (30, 12345, 9));
        assert_eq!(Stat::Skill.get().unwrap(), 14);
        assert_eq!(BloodEchoes.get().unwrap(), 12345);
        assert_eq!(Insight.get().unwrap(), 9);
        assert_eq!(ClearCount.get().unwrap(), 2);
    });
}

#[test]
fn value_commands_write_where_they_read() {
    let ((), game) = play(loaded(), || {
        BloodEchoes.set(999_999).unwrap();
        Insight.set(99).unwrap();
        Health.set(1).unwrap();
        ClearCount.set(40).unwrap();
        Quitout.execute().unwrap();
        assert_eq!(BloodEchoes.get().unwrap(), 999_999);
        assert_eq!(Health.get().unwrap(), 1);
    });
    assert_eq!(read(&game, STATS + 0x94), 999_999u32.to_le_bytes());
    assert_eq!(read(&game, STATS + 0x84), 99u32.to_le_bytes());
    assert_eq!(read(&game, PLAYER_CHR + 0x30f8), 1i32.to_le_bytes());
    assert_eq!(read(&game, GAME_DATA + 0x68), 7u32.to_le_bytes(), "NG+7");
    assert_eq!(read(&game, GAME + 0x8), [1]);
}

#[test]
fn before_a_save_loads_everything_is_unavailable() {
    // The managers exist on the title screen, the player doesn't.
    let mut title = game();
    title
        .put(WORLD_CHR_MAN, WORLD)
        .put(WORLD + 0x60, 0u64)
        .put(GAME_DATA_MAN, GAME_DATA)
        .put(GAME_DATA + 0x8, 0u64);
    play(title, || {
        assert!(!is_player_loaded());
        assert!(player().is_err() && target().is_err());
        assert!(player_game_data().is_err());
        assert!(Stat::Vitality.get().is_err());
        assert!(BloodEchoes.get().is_err() && BloodEchoes.set(5).is_err());
        assert!(Health.get().is_err());
        assert!(Quitout.execute().is_err());
    });
}

#[test]
fn nothing_reads_or_writes_without_the_game() {
    assert!(BloodEchoes.get().is_err() && BloodEchoes.set(1).is_err());
    assert!(ClearCount.get().is_err());
    assert!(get_event_flag(5901).is_err());
    assert!(NoDeath.is().is_err() && NoDeath.set(false).is_err());
    assert!(!crate::game_state::is_loaded());
    // Another game's memory is not Bloodborne's, whatever lies there.
    let mut other = FakeGame::new(GameVersion::DarkSouls3(DarkSouls3Version::Version1_15_2));
    other
        .put(GAME_DATA_MAN, GAME_DATA)
        .put(GAME_DATA + 0x68, 2u32);
    other.run(|| assert!(ClearCount.get().is_err()));
}

#[test]
fn pointers_are_kept_until_the_attachment_changes() {
    play(loaded(), || {
        assert_eq!(BloodEchoes.get().unwrap(), 12345);
        let other_save = GAME_DATA + 0x800;
        veyveytool_memory::sys::write::<u64>(Pointer::from(GAME_DATA + 0x8), other_save).unwrap();
        veyveytool_memory::sys::write::<u32>(Pointer::from(other_save + 0x94), 7).unwrap();
        assert_eq!(BloodEchoes.get().unwrap(), 12345);
        reattach();
        assert_eq!(BloodEchoes.get().unwrap(), 7);
        assert!(player().is_err(), "the old process's player");
    });
}

#[test]
fn characters_are_read_through_their_modules() {
    let mut game = game();
    put_chr(&mut game, ENEMY_CHR, 1020, 150, 600);
    let ((), game) = play(game, || {
        let mut chr = ChrIns::new(Pointer::from(ENEMY_CHR));
        assert_eq!((chr.get_hp().unwrap(), chr.max_hp().unwrap()), (150, 600));
        assert_eq!(chr.get_hp_pct().unwrap(), 25.0);
        assert_eq!(chr.current_animation().unwrap(), 3000);
        assert_eq!(chr.name_from_chr_id(), "Huntsman");
        assert_eq!(chr.last_act().unwrap(), 7);
        assert!(!chr.is_repeat_act().unwrap());
        chr.set_hp_pct(50.0).unwrap();
        chr.repeat_act(3).unwrap();
        assert!(chr.is_repeat_act().unwrap());
    });
    assert_eq!(read(&game, ENEMY_CHR + 0x30f8), 300i32.to_le_bytes());
    assert_eq!(read(&game, ENEMY_CHR + 0x5a61), [3, 7]);
}

#[test]
fn a_character_without_health_or_modules_is_no_division_or_wild_write() {
    let mut game = game();
    put_chr(&mut game, ENEMY_CHR, 999_999, 0, 0);
    game.put(PLAYER_CHR + 0x3b0, 0u64);
    play(game, || {
        let mut corpse = ChrIns::new(Pointer::from(ENEMY_CHR));
        assert_eq!(corpse.get_hp_pct().unwrap(), 0.0);
        assert!(corpse.set_hp_pct(50.0).is_err());
        assert_eq!(corpse.name_from_chr_id(), "");
        let mut unloading = ChrIns::new(Pointer::from(PLAYER_CHR));
        assert!(unloading.get_hp().is_err() && unloading.set_hp(5).is_err());
        assert!(unloading.last_act().is_err());
    });
}

#[test]
fn a_load_screen_drops_the_player_and_target() {
    let mut game = loaded();
    put_chr(&mut game, ENEMY_CHR, 1100, 150, 600);
    game.put(SAVED_TARGET, ENEMY_CHR);
    let in_world = |loaded: bool| {
        let chr = if loaded { PLAYER_CHR } else { 0 };
        veyveytool_memory::sys::write::<u64>(Pointer::from(WORLD + 0x60), chr).unwrap();
        crate::update();
    };
    let ((), game) = play(game, || {
        crate::update();
        assert_eq!(target().unwrap().name_from_chr_id(), "Rat");
        assert_eq!(HealthPercentage.get().unwrap(), 25.0);
        in_world(false);
        assert!(!is_player_loaded());
        assert!(player().is_err() && target().is_err());
        in_world(true);
        assert!(is_player_loaded());
        assert_eq!(player().unwrap().get_hp().unwrap(), 400);
        // The enemy of the last area is gone until something is locked on.
        assert!(target().is_err());
    });
    assert_eq!(read(&game, SAVED_TARGET), [0; 8]);
}

#[test]
fn target_commands_act_on_the_locked_enemy() {
    let mut game = loaded();
    put_chr(&mut game, ENEMY_CHR, 1100, 150, 600);
    game.put(SAVED_TARGET, ENEMY_CHR);
    let ((), game) = play(game, || {
        crate::update();
        RepeatLastAction.set(true).unwrap();
        assert!(RepeatLastAction.is().unwrap());
        Kill.execute().unwrap();
    });
    assert_eq!(read(&game, ENEMY_CHR + 0x5a61), [7, 7]);
    assert_eq!(read(&game, ENEMY_CHR + 0x30f8), [0; 4]);
    assert_eq!(read(&game, PLAYER_CHR + 0x30f8), 400i32.to_le_bytes());
}

/// One flag block: `(block, storage type, row or pointer)`.
type Block = (u32, i32, u64);

/// The flag manager with 1000 flags a block, 125 bytes a row, and `blocks`
/// (root, left child, right child).
fn put_flags(game: &mut FakeGame, blocks: [Block; 3]) {
    let node = |i: u64| FLAGS + 0x100 * (i + 1);
    let (root, end) = (node(4), node(5));
    game.put(EVENT_FLAG_MAN, FLAGS)
        .put(FLAGS + 0x1c, [1000u32, 125])
        .put(FLAGS + 0x28, FLAG_ROWS)
        .put(FLAGS + 0x38, root)
        .put(root + 0x8, node(0))
        .put(end, [0u8; 0x40])
        .put(end + 0x19, 1u8)
        .put(FLAG_ROWS, [0u8; 0x1000]);
    let children = [(node(1), node(2)), (end, end), (end, end)];
    for (i, ((block, kind, storage), (left, right))) in blocks.into_iter().zip(children).enumerate()
    {
        let at = node(i as u64);
        game.put(at, [0u8; 0x40])
            .put(at, left)
            .put(at + 0x10, right)
            .put(at + 0x20, block)
            .put(at + 0x28, kind)
            .put(at + 0x30, storage);
    }
}

#[test]
fn flags_are_bits_counted_from_the_top_of_their_byte() {
    let mut game = game();
    put_flags(&mut game, [(12_301, 1, 2), (5, 1, 0), (12_411, 1, 3)]);
    // Block 5, row 0: flag 5901 is bit 5 of byte 112 from the top.
    game.put(FLAG_ROWS + 112, 0b0000_0100u8);
    // Block 12411, row 3: the last flag of the row.
    game.put(FLAG_ROWS + 3 * 125 + 124, 0b0000_0001u8);
    // Block 12301, row 2: the first.
    game.put(FLAG_ROWS + 2 * 125, 0b1000_0000u8);
    play(game, || {
        let on = |id| get_event_flag(id).unwrap();
        assert!(on(5901) && !on(5900) && !on(5902));
        assert!(NightTime.is().unwrap());
        assert!(on(12_411_999) && !on(12_411_998));
        assert!(on(12_301_000) && !on(12_301_001));
    });
}

#[test]
fn flags_in_no_block_are_off() {
    let mut game = game();
    let own_storage = FLAG_ROWS + 0x800;
    put_flags(&mut game, [(20, 2, own_storage), (10, 3, 0), (30, 2, 0)]);
    game.put(own_storage, [0xffu8; 125]);
    play(game, || {
        let on = |id| get_event_flag(id).unwrap();
        // A block with storage of its own.
        assert!(on(20_000) && on(20_999));
        // Between, before and past the known blocks.
        assert!(!on(19_999) && !on(21_000) && !on(1) && !on(31_000));
        // An unknown storage type, and storage that isn't allocated.
        assert!(!on(10_000) && !on(30_000));
    });
}

#[test]
fn a_flag_tree_in_the_middle_of_a_change_is_an_error() {
    // The first node is its own child, on both sides.
    let mut circle = game();
    put_flags(&mut circle, [(5, 1, 0); 3]);
    let first = FLAGS + 0x100;
    circle.put(first, first).put(first + 0x10, first);
    play(circle, || {
        assert!(get_event_flag(5901).is_err() && get_event_flag(9001).is_err());
    });
    // Block numbers far outside any memory don't wrap around into it.
    let mut far = game();
    put_flags(&mut far, [(5, 1, u32::MAX as u64); 3]);
    far.put(FLAGS + 0x20, u32::MAX);
    play(far, || assert!(get_event_flag(5901).is_err()));
}

#[test]
fn an_empty_flag_manager_has_no_flags() {
    let mut empty = game();
    put_flags(&mut empty, [(5, 1, 0); 3]);
    empty.put(FLAGS + 0x1c, 0u32);
    play(empty, || assert!(!get_event_flag(5901).unwrap()));
    let mut missing = game();
    missing.put(EVENT_FLAG_MAN, 0u64);
    play(missing, || assert!(get_event_flag(5901).is_err()));
}

#[test]
fn a_boss_is_dead_once_its_flag_is_set() {
    let boss = |death_flag| Boss {
        name: "",
        coords: [0.0; 3],
        angle: 0.0,
        bonfire_id: 0,
        death_flag,
    };
    let mut game = game();
    put_flags(&mut game, [(12_411, 1, 0); 3]);
    game.put(FLAG_ROWS + 100, 0b1000_0000u8);
    play(game, || {
        assert!(!boss(12_411_800).is_alive());
        assert!(boss(12_411_700).is_alive());
    });
}

/// Maps the code the custom-function trampoline touches.
fn put_code(game: &mut FakeGame) {
    game.write(TRAMPOLINE_HOOK, &[0x90; 16])
        .write(HOOK_CAVE, &[0; 0x200])
        .write(CAVE, &[0; 0x500]);
}

#[test]
fn setting_a_flag_hands_its_id_to_the_games_function() {
    play(game(), || {
        let refused = set_event_flag(1, true).unwrap_err();
        assert_eq!(refused.to_string(), "Player not loaded");
    });
    for (state, encoded) in [(true, 1u32), (false, 0)] {
        let mut game = loaded();
        put_code(&mut game);
        // Nothing executes the fake's code, so the call times out.
        let (result, game) = play(game, || set_event_flag(12_411_800, state));
        assert!(result.unwrap_err().to_string().contains("did not complete"));
        let code: [u8; 0x100] = read(&game, CAVE + 1);
        let has = |bytes: &[u8]| code.windows(bytes.len()).any(|w| w == bytes);
        assert!(has(&12_411_800u32.to_le_bytes()));
        assert!(has(&EVENT_FLAG_MAN.to_le_bytes()));
        assert!(has(&(MODULE + 0x13cfcc0).to_le_bytes()));
        let id = code
            .windows(4)
            .position(|w| w == 12_411_800u32.to_le_bytes());
        let after = &code[id.unwrap() + 4..];
        assert!(after.windows(4).any(|w| w == encoded.to_le_bytes()));
        assert_ne!(read(&game, TRAMPOLINE_HOOK), [0x90u8; 5]);
    }
}

#[test]
fn a_call_that_still_runs_keeps_its_code_and_arguments() {
    let mut game = loaded();
    put_code(&mut game);
    game.put(CAVE, 2u8);
    let ((), game) = play(game, || {
        for result in [set_event_flag(12_411_800, true), Stat::Skill.set(20)] {
            let error = result.unwrap_err().to_string();
            assert!(error.contains("hasn't finished"), "{error}");
        }
    });
    assert_eq!(read(&game, CAVE), [2]);
    assert_eq!(read(&game, CAVE + 1), [0; 0x100]);
    assert_eq!(read(&game, LEVEL_UP), [0; 0x24]);
    assert_eq!(read(&game, TRAMPOLINE_HOOK), [0x90; 5]);
}

#[test]
fn the_trampoline_ends_before_the_next_hook() {
    let trampoline = crate::resources::ASM.get_function("trampoline");
    assert!(trampoline.bytes.len() <= 0x50, "{}", trampoline.bytes.len());
}

#[test]
fn a_stat_change_levels_up_by_the_difference() {
    let change = |stat: Stat, value| {
        let mut game = loaded();
        put_code(&mut game);
        let (_, game) = play(game, || stat.set(value));
        let block: [u8; 0x24] = read(&game, LEVEL_UP);
        let (fields, _) = block.as_chunks::<4>();
        fields
            .iter()
            .map(|b| i32::from_le_bytes(*b))
            .collect::<Vec<_>>()
    };
    // Two unused, the level, then the stats in the game's order.
    let raised = change(Stat::Strength, 20);
    assert_eq!(raised, [0, 0, 37, 21, 12, 20, 14, 5, 6]);
    let lowered = change(Stat::Vitality, 11);
    assert_eq!(lowered, [0, 0, 20, 11, 12, 13, 14, 5, 6]);
    let capped = change(Stat::Arcane, 500);
    assert_eq!(capped, [0, 0, 123, 21, 12, 13, 14, 5, 99]);
}

#[test]
fn debug_flags_each_have_their_own_byte() {
    let mut game = game();
    game.put(CHR_DBG_FLAGS, [0u8; 0x20]);
    let ((), game) = play(game, || {
        assert!(!AllNoDamage.is().unwrap());
        AllNoDamage.set(true).unwrap();
        EnablePlayerReload.toggle().unwrap();
        assert!(AllNoDamage.is().unwrap() && EnablePlayerReload.is().unwrap());
    });
    let mut expected = [0u8; 0x20];
    (expected[0x9], expected[0x11]) = (1, 1);
    assert_eq!(read(&game, CHR_DBG_FLAGS), expected);
}

#[test]
fn no_death_patches_the_game_and_puts_it_back() {
    let mut game = game();
    game.put(NO_DEATH_HOOK, NO_DEATH_CODE);
    put_code(&mut game);
    let (patched, game) = play(game, || {
        assert!(!NoDeath.is().unwrap());
        NoDeath.set(true).unwrap();
        assert!(NoDeath.is().unwrap());
        let hook = veyveytool_memory::sys::read::<[u8; 5]>(Pointer::from(NO_DEATH_HOOK)).unwrap();
        NoDeath.set(false).unwrap();
        assert!(!NoDeath.is().unwrap());
        hook
    });
    // A jump to the cave, relative to the instruction after it.
    assert_eq!(patched[0], 0xe9);
    let distance = i32::from_le_bytes(patched[1..].try_into().unwrap());
    let landing = (NO_DEATH_HOOK + 5).checked_add_signed(distance.into());
    assert_eq!(landing, Some(HOOK_CAVE + 0x50));
    assert_eq!(read(&game, NO_DEATH_HOOK), NO_DEATH_CODE);
}

#[test]
fn the_load_state_starts_from_the_game() {
    play(game(), || {
        assert!(!is_player_loaded());
        GAME_STATE.update();
        assert!(!is_player_loaded());
    });
}
