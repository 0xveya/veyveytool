//! Pieces shared by the per-game photo-mode camera modules.
//!
//! FromSoftware games since Dark Souls keep their render camera in the same
//! shape: camera-to-world rows R, U, F and position C as four f32x4 at
//! +0x10..+0x50 (left-handed, +Y up, +Z forward), then the vertical FoV in
//! radians, aspect, near and far. Each game refreshes that camera from its
//! source cameras in one place; a free camera NOPs those stores so writes
//! from a tool stick.
use {
    crate::{
        aob_scanner::{AobScanner, pattern::AobScan},
        attached,
        sys::{read, write, write_bytes},
    },
    anyhow::{Context, Result, ensure},
};

/// A game's render camera.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Camera {
    /// Camera-to-world basis rows: right, up, forward (left-handed, +Z forward).
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub forward: [f32; 3],
    /// Position in the game's world (or map block) coordinates.
    pub position: [f32; 3],
    /// Vertical field of view in radians.
    pub fov: f32,
    pub aspect: f32,
    pub near: f32,
    pub far: f32,
}

const MATRIX: u64 = 0x10;
const LENS: u64 = 0x50;

/// Read the camera whose rows start at `at + 0x10`.
pub fn read_camera(at: u64) -> Result<Camera> {
    let lens = read::<[f32; 4]>(at + LENS)?;
    read_rows(at + MATRIX, lens[0], lens[1], lens[2], lens[3])
}

/// Read four camera-to-world rows at `matrix` and pair them with a lens.
pub fn read_rows(matrix: u64, fov: f32, aspect: f32, near: f32, far: f32) -> Result<Camera> {
    let rows = read::<[[f32; 4]; 4]>(matrix)?;
    let xyz = |r: [f32; 4]| [r[0], r[1], r[2]];
    ensure!(
        rows.iter()
            .flatten()
            .chain(&[fov, aspect, near, far])
            .all(|v| v.is_finite())
            && fov > 0.,
        "camera is not ready"
    );
    Ok(Camera {
        right: xyz(rows[0]),
        up: xyz(rows[1]),
        forward: xyz(rows[2]),
        position: xyz(rows[3]),
        fov,
        aspect,
        near,
        far,
    })
}

/// Write pose and FoV into the camera at `at`. Aspect, near and far stay the
/// game's.
pub fn write_camera(
    at: u64,
    right: [f32; 3],
    up: [f32; 3],
    forward: [f32; 3],
    position: [f32; 3],
    fov: f32,
) -> Result<()> {
    write_rows(at + MATRIX, at + LENS, right, up, forward, position, fov)
}

/// Write rows at `matrix` and the vertical FoV (radians) at `fov_at`.
pub fn write_rows(
    matrix: u64,
    fov_at: u64,
    right: [f32; 3],
    up: [f32; 3],
    forward: [f32; 3],
    position: [f32; 3],
    fov: f32,
) -> Result<()> {
    ensure!(
        right
            .iter()
            .chain(&up)
            .chain(&forward)
            .chain(&position)
            .all(|v| v.is_finite())
            && fov.is_finite()
            && fov > 0.,
        "invalid camera"
    );
    let row = |v: [f32; 3], w: f32| [v[0], v[1], v[2], w];
    let rows = [
        row(right, 0.),
        row(up, 0.),
        row(forward, 0.),
        row(position, 1.),
    ];
    write(matrix, rows)?;
    write(fov_at, fov)?;
    Ok(())
}

/// The absolute address an AOB pattern resolves to in the attached game.
pub fn scan(pattern: &'static AobScan) -> Result<u64> {
    let rva = AobScanner::memory(pattern)?
        .scan()
        .with_context(|| format!("{} not found; unsupported game version", pattern.name))?;
    Ok(attached::module_base() + rva)
}

/// Write `patched` when `on`, else `original`, after checking the site holds
/// one of the two.
pub fn toggle_bytes(at: u64, original: &[u8], patched: &[u8], on: bool) -> Result<()> {
    let current = read_bytes(at, original.len())?;
    ensure!(
        current == original || current == patched,
        "unexpected code at {at:#x}: {current:02x?}; unsupported game version"
    );
    write_bytes(at, if on { patched } else { original })?;
    Ok(())
}

/// Whether the site no longer holds `original`.
pub fn is_patched(at: u64, original: &[u8]) -> Result<bool> {
    Ok(read_bytes(at, original.len())? != original)
}

fn read_bytes(at: u64, len: usize) -> Result<Vec<u8>> {
    let mut bytes = vec![0; len];
    crate::sys::read_bytes(at, &mut bytes)?;
    Ok(bytes)
}

/// A multi-byte NOP of `len` bytes (2..=7).
pub fn nop(len: usize) -> &'static [u8] {
    match len {
        2 => &[0x66, 0x90],
        3 => &[0x0f, 0x1f, 0x00],
        4 => &[0x0f, 0x1f, 0x40, 0x00],
        5 => &[0x0f, 0x1f, 0x44, 0x00, 0x00],
        6 => &[0x66, 0x0f, 0x1f, 0x44, 0x00, 0x00],
        7 => &[0x0f, 0x1f, 0x80, 0x00, 0x00, 0x00, 0x00],
        _ => panic!("no {len}-byte NOP"),
    }
}

/// Patch or restore each `(offset, original)` store after `base` with NOPs.
pub fn toggle_stores(base: u64, stores: &[(u64, &[u8])], on: bool) -> Result<()> {
    for (offset, original) in stores {
        toggle_bytes(base + offset, original, nop(original.len()), on)?;
    }
    Ok(())
}

/// Optional controls resolve independently of the camera itself.
pub fn cached_scan(pattern: &'static AobScan) -> Result<u64> {
    use std::sync::Mutex;
    static SITES: Mutex<Vec<(u32, &'static str, u64)>> = Mutex::new(Vec::new());
    let pid = attached::pid()?.as_u32();
    let mut sites = SITES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    sites.retain(|(owner, _, _)| *owner == pid);
    if let Some((_, _, address)) = sites.iter().find(|(_, key, _)| *key == pattern.name) {
        return Ok(*address);
    }
    let at = scan(pattern)?;
    sites.push((pid, pattern.name, at));
    Ok(at)
}
