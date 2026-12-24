//! Where Dark Souls Remastered deals damage. Ported from AutoHitCounter, see
//! resources/LICENSE.AutoHitCounter.
use {
    crate::mem,
    veyveytool_game::hits::{self, HitCounter, Hook, Original::Code},
    veyveytool_memory::{asm::AsmFolder, game_version::DarkSouls1Version, sys},
};

static ASM: AsmFolder = veyveytool_game_macros::asm_folder!("src/resources/asm_hits");

pub static HITS: HitCounter = HitCounter {
    asm: || &ASM,
    helpers: &[],
    hooks: || HOOKS,
    flags: &["env_death_flag", "aux_flag", "throw_flag"],
    passing: &["throw_flag"],
    table: include_str!("hits.tsv"),
    version: hits::version::<DarkSouls1Version>,
    slot: || Ok(mem::read_cave()? + SLOT),
    allocate: |size, slot| {
        sys::allocate(size, slot, |code| {
            mem::with_cave(|cave| mem::run_code(cave, &sys::call::keep_registers(&code.bytes)?))
        })
    },
};

/// The cave's first bytes, in front of what remote calls use.
const SLOT: u64 = 0;

static HOOKS: &[Hook] = &[
    Hook {
        name: "hit",
        original: Code(&[&[0x48, 0x89, 0x6c, 0x24, 0x10]]),
    },
    Hook {
        name: "apply_health_delta",
        original: Code(&[&[0x48, 0x89, 0x7c, 0x24, 0x40]]),
    },
    Hook {
        name: "kill_chr",
        original: Code(&[
            &[0x48, 0x89, 0x5c, 0x24, 0xf8],
            &[0x48, 0x8d, 0x64, 0x24, 0xf8],
        ]),
    },
    Hook {
        name: "check_aux_attacker",
        original: Code(&[&[0x0f, 0xb6, 0x80, 0x56, 0x01, 0x00, 0x00]]),
    },
    Hook {
        name: "aux_proc",
        original: Code(&[&[0x44, 0x8b, 0x83, 0x34, 0x04, 0x00, 0x00]]),
    },
    Hook {
        name: "clear_throw_state",
        original: Code(&[&[0x48, 0x8b, 0x8b, 0x48, 0x04, 0x00, 0x00]]),
    },
    Hook {
        name: "set_throw_state",
        original: Code(&[&[0x81, 0x8b, 0xdc, 0x01, 0x00, 0x00, 0x00, 0x00, 0x20, 0x00]]),
    },
    Hook {
        name: "check_hit_entity_id",
        original: Code(&[
            &[0x48, 0x8b, 0xcf, 0xff, 0x90, 0x68, 0x04, 0x00, 0x00],
            &[0x48, 0x89, 0xf9, 0xff, 0x90, 0x68, 0x04, 0x00, 0x00],
        ]),
    },
    Hook {
        name: "run_start",
        original: Code(&[&[0xb9, 0x67, 0x2b, 0x00, 0x00]]),
    },
];

#[test]
fn every_version_has_its_places() {
    use veyveytool_memory::{game_version::GameVersion, testing::FakeGame};
    FakeGame::new(GameVersion::DarkSouls1(DarkSouls1Version::Version1_0_3_1)).run(|| {
        assert!(HITS.is_supported());
        let versions: Vec<_> = HITS.versions().collect();
        hits::check::all_versions(&HITS, &versions);
    });
}
