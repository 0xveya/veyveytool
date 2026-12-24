//! Where Dark Souls II deals damage. Ported from AutoHitCounter, see
//! resources/LICENSE.AutoHitCounter.
use {
    crate::{mem, offsets::code_cave::CaveAddr},
    veyveytool_game::hits::{self, HitCounter, Hook, Original::Code},
    veyveytool_memory::{
        address::Address, asm::AsmFolder, attached::is_32, game_version::DarkSouls2Version, sys,
    },
};

static SCHOLAR_ASM: AsmFolder =
    veyveytool_game_macros::asm_folder!("src/resources/asm_hits_scholar");
static VANILLA_ASM: AsmFolder =
    veyveytool_game_macros::asm_folder!("src/resources/asm_hits_vanilla", x86);

pub static HITS: HitCounter = HitCounter {
    asm: || if is_32() { &VANILLA_ASM } else { &SCHOLAR_ASM },
    helpers: &["player_dead"],
    hooks: || {
        if is_32() {
            VANILLA_HOOKS
        } else {
            SCHOLAR_HOOKS
        }
    },
    flags: &["aux_flag", "wet_poison_flag", "ignore_spikes_flag"],
    passing: &["wet_poison_flag"],
    table: include_str!("hits.tsv"),
    version: hits::version::<DarkSouls2Version>,
    slot: || Ok(CaveAddr::HitMemory.ptr()),
    allocate: |size, slot| sys::allocate(size, slot, mem::run_custom_function),
};

static SCHOLAR_HOOKS: &[Hook] = &[
    Hook {
        name: "hit",
        original: Code(&[&[0x48, 0x89, 0x5c, 0x24, 0x10]]),
    },
    Hook {
        name: "general_apply_damage",
        original: Code(&[&[0x8b, 0x8b, 0x68, 0x01, 0x00, 0x00]]),
    },
    Hook {
        name: "kill_box",
        original: Code(&[&[0x4c, 0x8b, 0x01, 0x89, 0x54, 0x24, 0x10]]),
    },
    Hook {
        name: "count_aux_hit",
        original: Code(&[&[0x4c, 0x8b, 0x01, 0x48, 0x63, 0xc2]]),
    },
    Hook {
        name: "clear_wet_poison_bit",
        original: Code(&[&[0x20, 0x84, 0x2a, 0x20, 0x01, 0x00, 0x00]]),
    },
    Hook {
        name: "stagger_check",
        original: Code(&[&[0x41, 0x88, 0x4e, 0x17, 0x48, 0x8b, 0x47, 0x08]]),
    },
    Hook {
        name: "run_start",
        original: Code(&[&[0x48, 0x89, 0x83, 0x60, 0x13, 0x00, 0x00]]),
    },
];

static VANILLA_HOOKS: &[Hook] = &[
    Hook {
        name: "hit",
        original: Code(&[
            &[0x55, 0x8b, 0xec, 0x83, 0xec, 0x08],
            &[0x55, 0x89, 0xe5, 0x83, 0xec, 0x08],
        ]),
    },
    Hook {
        name: "general_apply_damage",
        original: Code(&[&[0x8b, 0x86, 0xfc, 0x00, 0x00, 0x00]]),
    },
    Hook {
        name: "kill_box",
        original: Code(&[&[0x8b, 0x01, 0x8b, 0x4d, 0x08]]),
    },
    Hook {
        name: "count_aux_hit",
        original: Code(&[&[0xf3, 0x0f, 0x10, 0x55, 0x0c]]),
    },
    Hook {
        name: "clear_wet_poison_bit",
        original: Code(&[&[0x8d, 0x94, 0x1a, 0x10, 0x01, 0x00, 0x00]]),
    },
    Hook {
        name: "stagger_check",
        original: Code(&[&[0x88, 0x4f, 0x17, 0x8b, 0x56, 0x10]]),
    },
    Hook {
        name: "run_start",
        original: Code(&[&[0x89, 0x8b, 0x60, 0x13, 0x00, 0x00]]),
    },
];

#[test]
fn every_version_has_its_places() {
    use veyveytool_memory::{game_version::GameVersion, testing::FakeGame};
    for (version, name) in [
        (DarkSouls2Version::Scholar1_0_3, "Scholar"),
        (DarkSouls2Version::Vanilla1_0_12, "Vanilla"),
    ] {
        FakeGame::new(GameVersion::DarkSouls2(version)).run(|| {
            assert!(HITS.is_supported());
            let versions: Vec<_> = (HITS.versions())
                .filter(|version| version.starts_with(name))
                .collect();
            hits::check::all_versions(&HITS, &versions);
        });
    }
}
