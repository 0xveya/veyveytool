//! Where Elden Ring deals damage. Ported from AutoHitCounter, see
//! resources/LICENSE.AutoHitCounter.
use {
    crate::{mem, offsets::code_cave::CaveAddr},
    veyveytool_game::hits::{
        self, HitCounter, Hook,
        Original::{Code, Near},
    },
    veyveytool_memory::{address::Address, asm::AsmFolder, game_version::EldenRingVersion, sys},
};

static ASM: AsmFolder = veyveytool_game_macros::asm_folder!("src/resources/asm_hits");

pub static HITS: HitCounter = HitCounter {
    asm: || &ASM,
    helpers: &["player_dead"],
    hooks: || HOOKS,
    flags: &[
        "aux_flag",
        "stagger_flag",
        "state_info_flag",
        "deflect_tear_flag",
        "throw_flag",
        "raptor_flag",
        "kill_box_counted_flag",
        "throw_transition_flag",
    ],
    passing: &["throw_flag", "kill_box_counted_flag"],
    table: include_str!("hits.tsv"),
    version: hits::version::<EldenRingVersion>,
    slot: || Ok(CaveAddr::HitMemory.ptr()),
    allocate: |size, slot| sys::allocate(size, slot, mem::run_custom_function),
};

static HOOKS: &[Hook] = &[
    Hook {
        name: "hit",
        original: Code(&[&[0x48, 0x89, 0x5c, 0x24, 0x08]]),
    },
    Hook {
        name: "fall_damage",
        original: Code(&[&[0xc6, 0x44, 0x24, 0x30, 0x01]]),
    },
    Hook {
        name: "kill_box",
        original: Near(&[0xe8], "is_no_death_enabled"),
    },
    Hook {
        name: "aux_damage_attacker",
        original: Code(&[&[0x48, 0x8b, 0x8b, 0x90, 0x01, 0x00, 0x00]]),
    },
    Hook {
        name: "aux_proc",
        original: Code(&[&[0x09, 0x83, 0xb8, 0x00, 0x00, 0x00]]),
    },
    Hook {
        name: "sp_effect_tick_damage",
        original: Code(&[&[0xf3, 0x0f, 0x11, 0x44, 0x24, 0x20]]),
    },
    Hook {
        name: "stagger_endure",
        original: Code(&[&[0x45, 0x0f, 0x57, 0xc9, 0x84, 0xc0]]),
    },
    Hook {
        name: "env_killing",
        original: Near(&[0xe8], "env_killing_original"),
    },
    Hook {
        name: "check_state_info",
        original: Code(&[&[0x0f, 0xb6, 0x81, 0x59, 0x02, 0x00, 0x00]]),
    },
    Hook {
        name: "deflect_tear",
        original: Code(&[&[0xf3, 0x0f, 0x10, 0x6d, 0xa0]]),
    },
    Hook {
        name: "kill_chr",
        original: Code(&[
            &[0x48, 0x8b, 0xd9, 0x48, 0x8b, 0x89, 0x90, 0x01, 0x00, 0x00],
            &[0x48, 0x89, 0xcb, 0x48, 0x8b, 0x89, 0x90, 0x01, 0x00, 0x00],
        ]),
    },
    Hook {
        name: "handle_throw",
        original: Code(&[&[0xbf, 0x01, 0x00, 0x00, 0x00]]),
    },
    Hook {
        name: "clear_throw_state",
        original: Code(&[&[0x40, 0x53, 0x48, 0x83, 0xec, 0x30]]),
    },
    Hook {
        name: "run_start",
        original: Code(&[&[0xba, 0x05, 0x00, 0x00, 0x00]]),
    },
];

#[test]
fn every_version_has_its_places() {
    use veyveytool_memory::{game_version::GameVersion, testing::FakeGame};
    FakeGame::new(GameVersion::EldenRing(EldenRingVersion::Version2_7_2)).run(|| {
        assert!(HITS.is_supported());
        let versions: Vec<_> = HITS.versions().collect();
        hits::check::all_versions(&HITS, &versions);
    });
}
