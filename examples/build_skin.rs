//! Writes `crates/games/ds1/src/skin/model.rs`: which face-texture coefficients
//! give the body a color in Dark Souls Remastered.
//!
//! The game adds 50 modes, each a 128x128 texture weighed by one coefficient, to
//! a mean face. Both are in its `facegen/FaceGen.fgbnd`. This solves for the
//! coefficients that bring every pixel closest to one color, preferring small
//! ones. The answer is linear in the color.
use anyhow::{Context, Result, ensure};
use std::fmt::Write as _;
use std::path::PathBuf;
use veyveytool_formats::bnd::{self, BinderFile};

const MODES: usize = 50;
const SIZE: usize = 128;
const PIXELS: usize = SIZE * SIZE;
const CHANNELS: usize = 3;
/// What one step of a coefficient's byte adds of its mode. Bytes go from -10 to
/// 10 with 128 in the middle: measured in the game by stepping the first one.
const STEP: f64 = 10. / 128.;
/// How much a large coefficient counts against a wrong color. Lower and the skin
/// gets blotches, higher and strong colors turn pale.
const SMALL: f64 = 0.01;

/// The coefficients of the first mode's equation, then of the second's and so
/// on, each followed by what they add up to for no color, red, green and blue.
type Equations = [[f64; MODES + 4]; MODES];

fn main() -> Result<()> {
    let game: PathBuf = std::env::args_os()
        .nth(1)
        .context("Pass the folder of Dark Souls Remastered")?
        .into();
    let binder = std::fs::read(game.join("facegen/FaceGen.fgbnd"))?;
    let files = bnd::read(&binder)?;
    let modes = modes(find(&files, "face.egt")?)?;
    let mean = mean_face(find(&files, "face.bmp")?)?;
    let model = solve(equations(&modes, &mean))?;

    let mut out = String::from(
        "// Written by `mise run skin:model` from the game's own face data.\n\
         /// `[base, red, green, blue]` per coefficient: `base + red * r + ...`, rounded\n\
         /// and clamped to a byte.\n\
         #[rustfmt::skip]\n\
         pub const MODEL: [[f64; 4]; 50] = [\n",
    );
    for [base, red, green, blue] in model {
        writeln!(out, "    [{base:.4}, {red:.5}, {green:.5}, {blue:.5}],")?;
    }
    out.push_str("];\n");
    let path = "crates/games/ds1/src/skin/model.rs";
    std::fs::write(path, out).with_context(|| format!("Write {path}"))
}

fn find<'a>(files: &'a [BinderFile], name: &str) -> Result<&'a [u8]> {
    let file = files.iter().find(|file| file.file_name() == name);
    Ok(&file.with_context(|| format!("No {name}"))?.data)
}

/// FaceGen's EGT: a 64-byte header, then a scale and one plane of signed bytes
/// per channel for each mode.
fn modes(egt: &[u8]) -> Result<Vec<Vec<f64>>> {
    let number = |at: usize| egt[at..at + 4].try_into().map(u32::from_le_bytes);
    ensure!(
        egt.starts_with(b"FREGT") && egt.len() > 64,
        "Not an EGT file"
    );
    ensure!(
        [number(8)?, number(12)?, number(16)?] == [SIZE as u32, SIZE as u32, MODES as u32],
        "Not {MODES} modes of {SIZE}x{SIZE}"
    );
    let mode = 4 + PIXELS * CHANNELS;
    let modes: Vec<_> = (egt[64..].chunks_exact(mode).take(MODES))
        .map(|mode| {
            let (scale, planes) = mode.split_first_chunk().expect("a chunk has a scale");
            let scale = f64::from(f32::from_le_bytes(*scale)) * STEP;
            (planes
                .iter()
                .map(|value| f64::from(value.cast_signed()) * scale))
            .collect()
        })
        .collect();
    ensure!(modes.len() == MODES, "The EGT file ends early");
    Ok(modes)
}

/// The mean face, by channel like the modes. A bitmap has blue first.
fn mean_face(bitmap: &[u8]) -> Result<Vec<f64>> {
    let start = bitmap.get(10..14).context("No bitmap header")?;
    let start = u32::from_le_bytes(start.try_into()?) as usize;
    let pixels = bitmap
        .get(start..start + PIXELS * CHANNELS)
        .context("The bitmap is too small")?;
    Ok([2, 1, 0]
        .into_iter()
        .flat_map(|channel| pixels.iter().skip(channel).step_by(CHANNELS))
        .map(|value| f64::from(*value))
        .collect())
}

/// The least-squares conditions, averaged over the pixels.
fn equations(modes: &[Vec<f64>], mean: &[f64]) -> Equations {
    let average = |values: &mut dyn Iterator<Item = f64>| values.sum::<f64>() / PIXELS as f64;
    let dot = |a: &[f64], b: &[f64]| average(&mut a.iter().zip(b).map(|(a, b)| a * b));
    std::array::from_fn(|row| {
        let mode = &modes[row];
        std::array::from_fn(|column| match column.checked_sub(MODES) {
            None => dot(mode, &modes[column]) + if row == column { SMALL } else { 0. },
            Some(0) => -dot(mode, mean),
            Some(channel) => {
                let plane = &mode[(channel - 1) * PIXELS..channel * PIXELS];
                average(&mut plane.iter().copied())
            }
        })
    })
}

/// Gauss-Jordan elimination. The left side is symmetric and positive, so no
/// pivoting is needed.
fn solve(mut equations: Equations) -> Result<[[f64; 4]; MODES]> {
    for pivot in 0..MODES {
        let scale = equations[pivot][pivot];
        ensure!(scale > 1e-9, "The modes don't tell colors apart");
        let row = equations[pivot].map(|value| value / scale);
        for (index, other) in equations.iter_mut().enumerate() {
            let factor = other[pivot];
            if index != pivot {
                for (value, by) in other.iter_mut().zip(&row) {
                    *value -= factor * by;
                }
            }
        }
        equations[pivot] = row;
    }
    Ok(equations.map(|row| {
        [
            128. + row[MODES],
            row[MODES + 1],
            row[MODES + 2],
            row[MODES + 3],
        ]
    }))
}
