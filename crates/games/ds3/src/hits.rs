//! Where Dark Souls III deals damage. Ported from AutoHitCounter, see
//! resources/LICENSE.AutoHitCounter.
use {
    crate::{mem, offsets::code_cave::CaveAddr},
    veyveytool_game::hits::{
        self, HitCounter, Hook,
        Original::{Code, Near},
    },
    veyveytool_memory::{address::Address, asm::AsmFolder, game_version::DarkSouls3Version, sys},
};

static ASM: AsmFolder = veyveytool_game_macros::asm_folder!("src/resources/asm_hits");

pub static HITS: HitCounter = HitCounter {
    asm: || &ASM,
    helpers: &["player_dead"],
    hooks: || HOOKS,
    flags: &[
        "aux_flag",
        "stagger_flag",
        "fall_counted_flag",
        "throw_flag",
        "stored_height",
    ],
    passing: &["throw_flag"],
    table: include_str!("hits.tsv"),
    version: hits::version::<DarkSouls3Version>,
    slot: || Ok(CaveAddr::HitMemory.ptr()),
    allocate: |size, slot| sys::allocate(size, slot, mem::run_custom_function),
};

static HOOKS: &[Hook] = &[
    Hook {
        name: "hit",
        original: Code(&[&[0x48, 0x83, 0xec, 0x50, 0x48, 0x8b, 0x41, 0x08]]),
    },
    Hook {
        name: "check_aux_attacker",
        original: Code(&[
            &[0x4c, 0x8b, 0xdc, 0x49, 0x89, 0x4b, 0x08],
            &[0x49, 0x89, 0xe3, 0x49, 0x89, 0x4b, 0x08],
        ]),
    },
    Hook {
        name: "aux_proc",
        original: Code(&[&[0x41, 0x09, 0x42, 0x4c, 0x43, 0x8b, 0x4c, 0x9a, 0x24]]),
    },
    Hook {
        name: "jailer_drain",
        original: Code(&[&[0x76, 0x04, 0xf3, 0x0f, 0x59, 0xf0]]),
    },
    Hook {
        name: "apply_health_delta",
        original: Code(&[&[0x48, 0x8b, 0x49, 0x08, 0x41, 0x0f, 0xb6, 0xd0]]),
    },
    Hook {
        name: "kill_box",
        original: Code(&[
            &[0x48, 0x8b, 0xd9, 0x33, 0xd2],
            &[0x48, 0x89, 0xcb, 0x31, 0xd2],
            &[0x48, 0x8b, 0xd9, 0x31, 0xd2],
            &[0x48, 0x89, 0xcb, 0x33, 0xd2],
        ]),
    },
    Hook {
        name: "check_stagger_ignore",
        original: Code(&[&[0x45, 0x0f, 0x57, 0xc0, 0x85, 0xc0]]),
    },
    Hook {
        name: "store_fall_height",
        original: Near(&[0xf3, 0x0f, 0x59, 0x35], "float100"),
    },
    Hook {
        name: "is_fall_damage_disabled_hook",
        original: Near(&[0xe8], "is_fall_damage_disabled"),
    },
    Hook {
        name: "set_throw_state",
        original: Code(&[
            &[0x80, 0x8b, 0x11, 0x02, 0x00, 0x00, 0x20],
            &[0x80, 0x8b, 0x01, 0x02, 0x00, 0x00, 0x20],
        ]),
    },
    Hook {
        name: "clear_throw_state",
        original: Code(&[&[0x0f, 0x29, 0x74, 0x24, 0x40]]),
    },
    Hook {
        name: "run_start",
        original: Code(&[
            &[0x41, 0xb0, 0x01, 0x33, 0xd2],
            &[0x41, 0xb0, 0x01, 0x31, 0xd2],
        ]),
    },
];

#[test]
fn every_version_has_its_places() {
    use veyveytool_memory::{game_version::GameVersion, testing::FakeGame};
    FakeGame::new(GameVersion::DarkSouls3(DarkSouls3Version::Version1_15_2)).run(|| {
        assert!(HITS.is_supported());
        let versions: Vec<_> = HITS.versions().collect();
        hits::check::all_versions(&HITS, &versions);
    });
}
