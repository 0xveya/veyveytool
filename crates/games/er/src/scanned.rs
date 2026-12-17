//! Patch sites found by signature, ported from TarnishedTool. They resolve on
//! first use, so an unknown game version only disables these commands.

use veyveytool_memory::{
    aob_scanner::pattern::AobScan,
    attached::version,
    camera::cached_scan,
    game_version::{EldenRingVersion, EldenRingVersion::*},
    sys::{
        read, read_bytes,
        sys_error::{SysError, SysResult},
        write, write_bytes,
    },
};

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

/// Low and high hit collision hide the map geometry so the hits are visible.
pub(crate) fn draw_hits(draw: HitDraw, on: bool) -> anyhow::Result<()> {
    let hides_map = !matches!(draw, HitDraw::Ragdoll);
    write::<u8>(hit_draw_flag(draw)?, u8::from(on))?;
    if hides_map {
        hide_groups(&[0x1, 0x9], on)?;
    }
    Ok(())
}

const POISE_BARS: u64 = 0x69;

pub(crate) fn poise_bars() -> SysResult<bool> {
    let debug = read::<u64>(site(&WORLD_CHR_MAN_DBG)?)?;
    Ok(read::<u8>(debug + POISE_BARS)? != 0)
}

pub(crate) fn set_poise_bars(on: bool) -> anyhow::Result<()> {
    let debug = read::<u64>(site(&WORLD_CHR_MAN_DBG)?)?;
    anyhow::ensure!(debug != 0, "Debug manager not ready");
    write::<u8>(debug + POISE_BARS, u8::from(on))?;
    Ok(())
}
