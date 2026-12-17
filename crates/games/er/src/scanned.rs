//! Patch sites found by signature, ported from TarnishedTool. They resolve on
//! first use, so an unknown game version only disables these commands.

use veyveytool_memory::{
    address::{Address, POINTER},
    aob_scanner::pattern::AobScan,
    attached::version,
    camera::cached_scan,
    game_version::{EldenRingVersion, EldenRingVersion::*},
    sys::{
        install_hook, read, read_bytes,
        sys_error::{SysError, SysResult},
        write, write_bytes,
    },
};

use crate::{offsets::code_cave::CaveAddr, resources::ASM};

veyveytool_game_macros::addresses!("src/scanned.tsv");

fn site(scan: &'static AobScan) -> SysResult<u64> {
    crate::mem::ensure_game()?;
    cached_scan(scan).map_err(|_| SysError::UnsupportedFeature { feature: scan.name })
}

/// A code site that holds `original` normally and `patched` while on.
pub(crate) struct Bytes {
    scan: &'static AobScan,
    original: fn() -> SysResult<&'static [u8]>,
    patched: &'static [u8],
}

impl Bytes {
    pub(crate) fn is(&self) -> SysResult<bool> {
        let at = site(self.scan)?;
        let mut current = vec![0; self.patched.len()];
        read_bytes(at, &mut current)?;
        Ok(current == self.patched)
    }

    pub(crate) fn set(&self, on: bool) -> anyhow::Result<()> {
        let at = site(self.scan)?;
        let original = (self.original)()?;
        let mut current = vec![0; original.len()];
        read_bytes(at, &mut current)?;
        anyhow::ensure!(
            current == original || current == self.patched,
            "Unexpected code at {}; unsupported game version",
            self.scan.name
        );
        write_bytes(at, if on { self.patched } else { original })?;
        Ok(())
    }
}

/// Runes from killed enemies are a call through the player's vtable whose
/// slot moved between patches.
pub(crate) static NO_RUNE_GAIN: Bytes = Bytes {
    scan: &NO_RUNES_FROM_ENEMIES,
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
    scan: &RUNE_ARC_LOSS,
    original: || Ok(&[0x74]),
    patched: &[0xeb],
};

pub(crate) static GUARANTEED_DROP: Bytes = Bytes {
    scan: &GET_ITEM_CHANCE,
    original: || Ok(&[0x41, 0x0f, 0xb7, 0xc0]),
    patched: &[0x66, 0xb8, 0x01, 0x00],
};

pub(crate) static FULL_SHOP_LINEUP: Bytes = Bytes {
    scan: &GET_SHOP_EVENT,
    original: || Ok(&[0x40, 0x53, 0x48, 0x83, 0xec, 0x40]),
    patched: &[0xb0, 0x01, 0xc3, 0x90, 0x90, 0x90],
};

pub(crate) static DRAW_PLAYER_SOUND: Bytes = Bytes {
    scan: &PLAYER_SOUND,
    original: || Ok(&[0x74]),
    patched: &[0x75],
};

/// Retail stubs that refuse event debug draws (`xor al, al; ret`).
static EVENT_DRAW: [Bytes; 2] = [
    Bytes {
        scan: &CAN_DRAW_EVENTS_1,
        original: || Ok(&[0x32, 0xc0]),
        patched: &[0xb0, 0x01],
    },
    Bytes {
        scan: &CAN_DRAW_EVENTS_2,
        original: || Ok(&[0x32, 0xc0]),
        patched: &[0xb0, 0x01],
    },
];

/// Debug text draws need this font setup skipped first, as TarnishedTool
/// does before any draw that prints text. Left patched; it only matters to
/// debug draws.
static DEBUG_FONT_PATCH: Bytes = Bytes {
    scan: &DEBUG_FONT,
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
    pub const MAP: &[u64] = &[0x1, 0x9, 0xb];
}

pub(crate) fn groups_hidden(groups: &[u64]) -> SysResult<bool> {
    let base = site(&GROUP_MASK)?;
    Ok(read::<u8>(base + groups[0])? == 0)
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
    hide_groups(&[0x1, 0x9], any)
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

/// A hook that jumps from `size` original bytes at a signature site to a
/// cave and only acts on the locked target (the target hook keeps
/// `SavedTargetPointer` current).
pub(crate) struct TargetHook {
    scan: &'static AobScan,
    asm: &'static str,
    cave: CaveAddr,
    original: &'static [u8],
}

impl TargetHook {
    pub(crate) fn is(&self) -> SysResult<bool> {
        let at = site(self.scan)?;
        let mut current = vec![0; self.original.len()];
        read_bytes(at, &mut current)?;
        Ok(current != self.original)
    }

    pub(crate) fn set(&self, on: bool) -> anyhow::Result<()> {
        let at = site(self.scan)?;
        let installed = self.is()?;
        if on == installed {
            return Ok(());
        }
        if !on {
            write_bytes(at, self.original)?;
            return Ok(());
        }
        let size = self.original.len() as u64;
        let mut fun = ASM.get_function(self.asm);
        fun.patch::<POINTER>("target_ptr_loc", CaveAddr::SavedTargetPointer);
        fun.patch_rel32("hook_loc", self.cave, at.add(size as i32), 4);
        install_hook(&fun.bytes, self.cave, at, size)?;
        Ok(())
    }
}

/// Keep the locked target's HP from going up.
pub(crate) static TARGET_NO_HEAL: TargetHook = TargetHook {
    scan: &TARGET_HEAL,
    asm: "no_heal_hook",
    cave: CaveAddr::NoHealHook,
    original: &[0x89, 0x81, 0x38, 0x01, 0x00, 0x00],
};

/// Let only the locked target's AI think.
pub(crate) static ONLY_TARGET_AI: TargetHook = TargetHook {
    scan: &SHOULD_UPDATE_AI,
    asm: "only_target_ai_hook",
    cave: CaveAddr::OnlyTargetAiHook,
    original: &[0x48, 0x89, 0x5c, 0x24, 0x08],
};
