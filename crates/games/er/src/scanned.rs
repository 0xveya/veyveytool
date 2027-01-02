//! Patch sites found by signature, ported from TarnishedTool. They resolve on
//! first use, so an unknown game version only disables these commands.

use veyveytool_memory::{
    address::{Address, POINTER},
    aob_scanner::cached_scan,
    aob_scanner::pattern::AobScan,
    asm::{AsmFunction, QWORD},
    attached::{self, PerAttachment, version},
    game_version::{EldenRingVersion, EldenRingVersion::*},
    sys::{
        install_hook, read, read_bytes,
        sys_error::{SysError, SysResult},
        write, write_bytes,
    },
};

use crate::{
    offsets::{
        code_cave::CaveAddr,
        module_offsets::{BasePointer, Function},
    },
    resources::ASM,
};

veyveytool_game_macros::addresses!("src/scanned.tsv");

pub(crate) fn site(scan: &'static AobScan) -> SysResult<u64> {
    crate::mem::ensure_game()?;
    cached_scan(scan).map_err(|_| SysError::UnsupportedFeature { feature: scan.name })
}

/// A code site that holds `original` normally and `patched` while on.
pub(crate) struct Bytes {
    scans: &'static [&'static AobScan],
    original: fn() -> SysResult<&'static [u8]>,
    patched: &'static [u8],
}

impl Bytes {
    // When the switch changes its own signature, a fresh attachment can
    // also find the enabled form. Both forms have exact byte checks.
    fn address(&self) -> SysResult<u64> {
        let owner = attached::generation();
        let found = self.scans.iter().find_map(|scan| site(scan).ok());
        if owner != attached::generation() {
            return Err(SysError::NotAttached);
        }
        found.ok_or(SysError::UnsupportedFeature {
            feature: self.scans[0].name,
        })
    }

    pub(crate) fn is(&self) -> SysResult<bool> {
        let at = self.address()?;
        let mut current = [0; 16];
        let current = &mut current[..self.patched.len()];
        read_bytes(at, current)?;
        Ok(current == self.patched)
    }

    pub(crate) fn set(&self, on: bool) -> anyhow::Result<()> {
        let at = self.address()?;
        let original = (self.original)()?;
        let mut current = [0; 16];
        let current = &mut current[..original.len()];
        read_bytes(at, current)?;
        anyhow::ensure!(
            current == original || current == self.patched,
            "Unexpected code at {}; unsupported game version",
            self.scans[0].name
        );
        write_bytes(at, if on { self.patched } else { original })?;
        Ok(())
    }
}

/// Runes from killed enemies are a call through the player's vtable whose
/// slot moved between patches.
pub(crate) static NO_RUNE_GAIN: Bytes = Bytes {
    scans: &[&NO_RUNES_FROM_ENEMIES],
    original: || {
        let version = version::<EldenRingVersion>().ok_or(SysError::NotAttached)?;
        Ok(if version <= Version1_6_0 {
            &[0x41, 0xff, 0x91, 0xa8, 0x05, 0x00, 0x00]
        } else if version <= Version2_0_1 {
            &[0x41, 0xff, 0x91, 0xb8, 0x05, 0x00, 0x00]
        } else {
            &[0x41, 0xff, 0x91, 0xc8, 0x05, 0x00, 0x00]
        })
    },
    patched: &[0x90; 7],
};

pub(crate) static NO_RUNE_ARC_LOSS: Bytes = Bytes {
    scans: &[&RUNE_ARC_LOSS, &RUNE_ARC_LOSS_ON],
    original: || Ok(&[0x74]),
    patched: &[0xeb],
};

pub(crate) static GUARANTEED_DROP: Bytes = Bytes {
    scans: &[&GET_ITEM_CHANCE, &GET_ITEM_CHANCE_ON],
    original: || Ok(&[0x41, 0x0f, 0xb7, 0xc0]),
    patched: &[0x66, 0xb8, 0x01, 0x00],
};

pub(crate) static FULL_SHOP_LINEUP: Bytes = Bytes {
    scans: &[&GET_SHOP_EVENT],
    original: || Ok(&[0x40, 0x53, 0x48, 0x83, 0xec, 0x40]),
    patched: &[0xb0, 0x01, 0xc3, 0x90, 0x90, 0x90],
};

pub(crate) static DRAW_PLAYER_SOUND: Bytes = Bytes {
    scans: &[&PLAYER_SOUND],
    original: || Ok(&[0x74]),
    patched: &[0x75],
};

/// Retail stubs that refuse event debug draws (`xor al, al; ret`).
static EVENT_DRAW: [Bytes; 2] = [
    Bytes {
        scans: &[&CAN_DRAW_EVENTS_1],
        original: || Ok(&[0x32, 0xc0]),
        patched: &[0xb0, 0x01],
    },
    Bytes {
        scans: &[&CAN_DRAW_EVENTS_2],
        original: || Ok(&[0x32, 0xc0]),
        patched: &[0xb0, 0x01],
    },
];

/// Debug text draws need this font setup skipped first, as TarnishedTool
/// does before any draw that prints text. Left patched; it only matters to
/// debug draws.
static DEBUG_FONT_PATCH: Bytes = Bytes {
    scans: &[&DEBUG_FONT],
    original: || Ok(&[0x48]),
    patched: &[0xc3],
};

pub(crate) fn prepare_debug_text() -> anyhow::Result<()> {
    DEBUG_FONT_PATCH.set(true)
}

pub(crate) fn events_drawn() -> SysResult<u64> {
    flag_behind(&CS_DBG_EVENT, 0x4)
}

pub(crate) fn draw_events(on: bool) -> anyhow::Result<()> {
    if on {
        prepare_debug_text()?;
        for stub in &EVENT_DRAW {
            stub.set(true)?;
        }
    }
    set_flag(events_drawn()?, on)
}

/// Render group switches: 1 draws the group, 0 hides it.
pub(crate) mod group {
    pub const CHARACTERS: &[u64] = &[0xd];
    /// Hidden by the low and high hit draws as well as by Hide Map.
    pub const MAP_GEOMETRY: &[u64] = &[0x1, 0x9];
    /// Only Hide Map touches this one, so it tells whether Hide Map is on.
    pub const MAP_REST: &[u64] = &[0xb];
}

pub(crate) fn groups_hidden(groups: &[u64]) -> SysResult<bool> {
    let base = site(&GROUP_MASK)?;
    for group in groups {
        if read::<u8>(base + group)? != 0 {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn map_hidden() -> SysResult<bool> {
    groups_hidden(group::MAP_REST)
}

/// Hide Map and the hit draws share the map geometry groups; each side only
/// shows them again when the other one doesn't need them hidden.
pub(crate) fn hide_map(hidden: bool) -> anyhow::Result<()> {
    hide_groups(group::MAP_REST, hidden)?;
    let hits = hit_drawn(HitDraw::Low)? || hit_drawn(HitDraw::High)?;
    hide_groups(group::MAP_GEOMETRY, hidden || hits)
}

pub(crate) fn hide_groups(groups: &[u64], hidden: bool) -> anyhow::Result<()> {
    let base = site(&GROUP_MASK)?;
    for group in groups {
        write::<u8>(base + group, u8::from(!hidden))?;
    }
    Ok(())
}

/// Collision debug draws live in a static block next to `WorldHitMan`.
pub(crate) enum HitDraw {
    Low,
    High,
    Ragdoll,
}

fn hit_draw_flag(draw: HitDraw) -> SysResult<u64> {
    let old = matches!(
        version::<EldenRingVersion>(),
        Some(Version1_4_1 | Version1_5_0)
    );
    let offset: i64 = match (draw, old) {
        (HitDraw::Low, false) => 0xc,
        (HitDraw::Low, true) => -0x14,
        (HitDraw::High, false) => 0xd,
        (HitDraw::High, true) => -0x13,
        (HitDraw::Ragdoll, false) => 0xf,
        (HitDraw::Ragdoll, true) => -0x11,
    };
    Ok(site(&WORLD_HIT_MAN)?.wrapping_add_signed(offset))
}

pub(crate) fn hit_drawn(draw: HitDraw) -> SysResult<bool> {
    Ok(read::<u8>(hit_draw_flag(draw)?)? != 0)
}

/// How hit collision is drawn (0 draws nothing, up to 5).
fn collision_mode_address() -> SysResult<u64> {
    let old = matches!(
        version::<EldenRingVersion>(),
        Some(Version1_4_1 | Version1_5_0)
    );
    Ok(site(&WORLD_HIT_MAN)?.wrapping_add_signed(if old { -0xc } else { 0x14 }))
}

pub(crate) const MAX_COLLISION_MODE: u8 = 5;

pub(crate) fn collision_mode() -> SysResult<u8> {
    read::<u8>(collision_mode_address()?)
}

pub(crate) fn set_collision_mode(mode: u8) -> anyhow::Result<()> {
    anyhow::ensure!(
        mode <= MAX_COLLISION_MODE,
        "Collision draw mode goes from 0 to {MAX_COLLISION_MODE}"
    );
    write::<u8>(collision_mode_address()?, mode)?;
    Ok(())
}

/// Low and high hit collision hide the map geometry so the hits are visible,
/// and need a draw mode: the first one on picks mode 1 if none is set, the
/// last one off clears it.
pub(crate) fn draw_hits(draw: HitDraw, on: bool) -> anyhow::Result<()> {
    if matches!(draw, HitDraw::Ragdoll) {
        write::<u8>(hit_draw_flag(draw)?, u8::from(on))?;
        return Ok(());
    }
    write::<u8>(hit_draw_flag(draw)?, u8::from(on))?;
    let any = hit_drawn(HitDraw::Low)? || hit_drawn(HitDraw::High)?;
    if on && collision_mode()? == 0 {
        set_collision_mode(1)?;
    } else if !any {
        set_collision_mode(0)?;
    }
    hide_groups(group::MAP_GEOMETRY, any || map_hidden()?)
}

/// One byte flags behind a pointer read from a static. A null owner reads as
/// an access error at a low address.
fn flag_behind(scan: &'static AobScan, offset: u64) -> SysResult<u64> {
    Ok(read::<u64>(site(scan)?)? + offset)
}

pub(crate) fn flag(address: u64) -> SysResult<bool> {
    Ok(read::<u8>(address)? != 0)
}

pub(crate) fn set_flag(address: u64, on: bool) -> anyhow::Result<()> {
    write::<u8>(address, u8::from(on))?;
    Ok(())
}

/// The static the navigation route draw switch lives 0x10 bytes before.
pub(crate) fn navigation_route() -> SysResult<u64> {
    Ok(site(&DRAW_PATHING)? - 0x10)
}

/// Blue targeting view for every enemy (+1 is the yellow one).
pub(crate) fn targeting_view() -> SysResult<u64> {
    site(&TARGET_VIEW)
}

/// Stop event scripts from running.
pub(crate) fn events_disabled() -> SysResult<u64> {
    flag_behind(&CS_DBG_EVENT, 0x28)
}

/// Seconds until a menu that opens takes the first press.
const USUAL_MENU_DELAY: f32 = 0.32;

pub(crate) fn skip_menu_delay(on: bool) -> SysResult {
    let unsupported = SysError::UnsupportedFeature {
        feature: MENU_DELAY.name,
    };
    // Found in older versions too, but there it's something else.
    if version::<EldenRingVersion>().is_none_or(|version| version < Version2_2_0) {
        return Err(unsupported);
    }
    let delay = site(&MENU_DELAY)?;
    if ![0., USUAL_MENU_DELAY].contains(&read::<f32>(delay)?) {
        return Err(unsupported);
    }
    write(delay, if on { 0. } else { USUAL_MENU_DELAY })
}

const POISE_BARS: u64 = 0x69;

pub(crate) fn poise_bars() -> SysResult<bool> {
    let debug = read::<u64>(site(&WORLD_CHR_MAN_DBG)?)?;
    Ok(read::<u8>(debug + POISE_BARS)? != 0)
}

pub(crate) fn set_poise_bars(on: bool) -> anyhow::Result<()> {
    if on {
        prepare_debug_text()?;
    }
    let debug = read::<u64>(site(&WORLD_CHR_MAN_DBG)?)?;
    anyhow::ensure!(debug != 0, "Debug manager not ready");
    write::<u8>(debug + POISE_BARS, u8::from(on))?;
    Ok(())
}

/// A hook that jumps from the original bytes at a signature site to code in
/// the cave and back.
pub(crate) struct CaveHook {
    scan: &'static AobScan,
    recovered: PerAttachment<Option<u64>>,
    asm: &'static str,
    cave: CaveAddr,
    original: &'static [u8],
    /// Where the hook returns to, from the site; usually `original.len()`.
    resume: u64,
    /// Patches the code's own relocations, given the hook site.
    fill: fn(&mut AsmFunction, u64) -> anyhow::Result<()>,
}

fn fill_target(fun: &mut AsmFunction, _site: u64) -> anyhow::Result<()> {
    fun.patch::<POINTER>("target_ptr_loc", CaveAddr::SavedTargetPointer);
    Ok(())
}

impl CaveHook {
    fn address(&self) -> SysResult<u64> {
        let recovered = self.recovered.get_or_try_init(|| -> SysResult<_> {
            crate::mem::ensure_game()?;
            // An installed jump can overwrite its own signature. On reattach
            // trust the return site only if it points back to this same cave.
            let cave = self.cave.u64_address();
            let offset = ASM.get_function(self.asm).reloc("hook_loc");
            let slot = cave + offset;
            let base = attached::module_base();
            if let Ok(rel) = read::<i32>(slot)
                && let Some(at) = (slot + 4).checked_add_signed(i64::from(rel) - self.resume as i64)
                && at >= base
                && at - base < attached::image_size()
                && self.current(at).is_ok_and(|(_, ours)| ours)
            {
                return Ok(Some(at));
            }
            Ok(None)
        })?;
        match recovered {
            Some(at) => Ok(at),
            None => site(self.scan),
        }
    }

    /// The site's current bytes, and whether they are this hook's jump.
    fn current(&self, at: u64) -> SysResult<([u8; 16], bool)> {
        let mut current = [0; 16];
        read_bytes(at, &mut current[..self.original.len()])?;
        let rel = i32::from_le_bytes([current[1], current[2], current[3], current[4]]);
        let target = (at + 5).wrapping_add_signed(rel.into());
        Ok((
            current,
            current[0] == 0xe9 && target == self.cave.u64_address(),
        ))
    }

    pub(crate) fn is(&self) -> SysResult<bool> {
        Ok(self.current(self.address()?)?.1)
    }

    pub(crate) fn set(&self, on: bool) -> anyhow::Result<()> {
        if on {
            return self.install(self.fill);
        }
        // Only undo our own jump; anything else at the site isn't ours to touch.
        let at = self.address()?;
        if self.current(at)?.1 {
            write_bytes(at, self.original)?;
        }
        Ok(())
    }

    /// (Re)write the cave code and the jump to it.
    pub(crate) fn install(
        &self,
        fill: impl FnOnce(&mut AsmFunction, u64) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        let at = self.address()?;
        let size = self.original.len() as u64;
        let (current, ours) = self.current(at)?;
        anyhow::ensure!(
            ours || &current[..self.original.len()] == self.original,
            "Unexpected code at {}; unsupported game version or another mod",
            self.scan.name
        );
        if ours {
            // Unhook before rewriting code the game may be running.
            write_bytes(at, self.original)?;
        }
        let mut fun = ASM.get_function(self.asm);
        fill(&mut fun, at)?;
        fun.patch_rel32("hook_loc", self.cave, at + self.resume, 4)?;
        install_hook(&fun.bytes, self.cave, at, size)?;
        Ok(())
    }
}

/// Keep the locked target's HP from going up.
pub(crate) static TARGET_NO_HEAL: CaveHook = CaveHook {
    recovered: PerAttachment::new(),
    scan: &TARGET_HEAL,
    asm: "no_heal_hook",
    cave: CaveAddr::NoHealHook,
    original: &[0x89, 0x81, 0x38, 0x01, 0x00, 0x00],
    resume: 6,
    fill: fill_target,
};

/// Let only the locked target's AI think.
pub(crate) static ONLY_TARGET_AI: CaveHook = CaveHook {
    recovered: PerAttachment::new(),
    scan: &SHOULD_UPDATE_AI,
    asm: "only_target_ai_hook",
    cave: CaveAddr::OnlyTargetAiHook,
    original: &[0x48, 0x89, 0x5c, 0x24, 0x08],
    resume: 5,
    fill: fill_target,
};

/// Rykard's mega attack checks for SpEffect 11941; report it missing.
pub(crate) static RYKARD_NO_MEGA: CaveHook = CaveHook {
    recovered: PerAttachment::new(),
    scan: &HAS_SPEFFECT,
    asm: "rykard_no_mega_hook",
    cave: CaveAddr::RykardHook,
    original: &[0x48, 0x8b, 0x49, 0x08, 0x48, 0x85, 0xc9],
    resume: 7,
    fill: |_, _| Ok(()),
};

/// Keeps one Divine Beast Dancing Lion's phase-change cooldowns from running
/// out; `install` it with that Lion's NpcParam ID.
pub(crate) static LION_COOLDOWN_LOCK: CaveHook = CaveHook {
    recovered: PerAttachment::new(),
    scan: &LION_COOLDOWN,
    asm: "lion_cooldown_hook",
    cave: CaveAddr::LionCooldownHook,
    original: &[0xf3, 0x0f, 0x59, 0x71, 0x08],
    resume: 5,
    fill: |_, _| Ok(()),
};

/// Mark a newly acquired map fragment's popup as seen and skip the dialog.
pub(crate) static NO_MAP_POPUP: CaveHook = CaveHook {
    recovered: PerAttachment::new(),
    scan: &MAP_POPUP,
    asm: "no_map_popup_hook",
    cave: CaveAddr::NoMapPopupHook,
    original: &[0x8b, 0x54, 0x24, 0x40, 0x48, 0x8b, 0xce],
    resume: 0xd,
    fill: |fun, _| {
        fun.patch::<POINTER>("virt_mem_flag", BasePointer::VirtualMemFlag);
        fun.patch::<POINTER>("fn_set_event", Function::SetEvent);
        Ok(())
    },
};

/// Only draw the blue targeting view for characters closer than the
/// distance in `TargetViewMaxDist` (stored squared).
pub(crate) static REDUCED_TARGET_VIEW: CaveHook = CaveHook {
    recovered: PerAttachment::new(),
    scan: &BLUE_TARGET_VIEW,
    asm: "reduced_target_view_hook",
    cave: CaveAddr::ReducedTargetViewHook,
    original: &[0x48, 0x8d, 0x54, 0x24, 0x40],
    resume: 5,
    fill: |fun, site| {
        fun.patch::<POINTER>("world_chr_man", BasePointer::WorldChrMan);
        fun.patch::<QWORD>(
            "player_ins",
            crate::offsets::world_chr_man::player_ins() as u64,
        );
        fun.patch::<POINTER>("max_dist_loc", CaveAddr::TargetViewMaxDist);
        fun.patch_rel32("skip_loc", CaveAddr::ReducedTargetViewHook, site + 0x141, 4)?;
        Ok(())
    },
};

pub(crate) fn target_view_distance() -> SysResult<f32> {
    Ok(read::<f32>(CaveAddr::TargetViewMaxDist)?.max(0.).sqrt())
}

pub(crate) fn set_target_view_distance(distance: f32) -> anyhow::Result<()> {
    let squared = distance * distance;
    anyhow::ensure!(
        distance > 0. && squared.is_finite(),
        "Enter a distance above 0"
    );
    write::<f32>(CaveAddr::TargetViewMaxDist, squared)?;
    Ok(())
}

/// The NpcParam ID the Lion cooldown lock is installed for, read back from
/// the cave code.
pub(crate) fn lion_locked_param() -> SysResult<u32> {
    let at = ASM.get_function("lion_cooldown_hook").reloc("npc_param");
    read::<u32>(u64::from(CaveAddr::LionCooldownHook.ptr()) + at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_can_be_disabled_after_reattaching() {
        use veyveytool_memory::{
            game_version::GameVersion,
            testing::{FakeGame, reattach},
        };
        let mut game = FakeGame::new(GameVersion::EldenRing(Version2_7_2));
        let base = 0x1_4000_0000;
        game.write(base, &[0; 0xf000]);
        game.write(base + 0x100, &[0x74, 9, 0x66, 0xc7, 0x81, 0xff]);
        game.write(
            base + 0x200,
            &[0x41, 0x0f, 0xb7, 0xc0, 0xc3, 0x45, 0x0f, 0xb7, 0x41, 0x42],
        );
        game.run(|| {
            for switch in [&NO_RUNE_ARC_LOSS, &GUARANTEED_DROP] {
                assert!(!switch.is().unwrap());
                switch.set(true).unwrap();
                reattach();
                assert!(switch.is().unwrap());
                switch.set(false).unwrap();
                assert!(!switch.is().unwrap());
            }
        });
    }

    #[test]
    fn reattaching_recovers_a_hook_that_replaced_its_signature() {
        use veyveytool_memory::{
            game_version::GameVersion,
            testing::{FakeGame, reattach},
        };
        let mut game = FakeGame::new(GameVersion::EldenRing(Version2_7_2));
        let base = 0x1_4000_0000;
        let hook = &LION_COOLDOWN_LOCK;
        game.write(base, &[0; 0xf000]);
        game.write(base + 0x100, hook.original);
        game.write(base + 0x4000000 + hook.cave as u64, &[0; 64]);
        game.run(|| {
            hook.set(true).unwrap();
            reattach();
            assert!(hook.is().unwrap());
            hook.set(false).unwrap();
            assert_eq!(read::<[u8; 5]>(base + 0x100).unwrap(), hook.original);
        });
    }

    #[test]
    fn lion_lock_keeps_a_full_npc_param() {
        let mut fun = ASM.get_function("lion_cooldown_hook");
        assert_eq!(fun.reloc("npc_param"), 4);
        assert_eq!(&fun.bytes[..4], &[0x41, 0x81, 0x7e, 0x60]);
    }
}
