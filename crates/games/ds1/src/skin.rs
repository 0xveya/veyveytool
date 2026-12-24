//! Body color of the player character.
//!
//! The game keeps no RGB value for it: the color comes from 50 face-texture
//! coefficients in the player's data. The game turns them into a texture when it
//! builds the character, so a change shows after the next loading screen.
//! `examples/build_skin.rs` says which coefficients give which color.
mod model;

use {
    crate::player,
    model::MODEL,
    veyveytool_memory::{
        address::ChainReadExt,
        sys::{self, sys_error::SysResult},
    },
};

/// Red, green, blue.
pub type Rgb = [u8; 3];
/// The character's 50 coefficients, one byte each.
pub type Coefficients = [u8; 50];

/// 50 more coefficients, of the shape of the face, are in front of the color.
const SHAPE: u64 = 0x4e0;
const COEFFICIENTS: u64 = 0x512;
const NAME: u64 = 0xa8;

/// The coefficients that give the body this color.
pub fn encode([red, green, blue]: Rgb) -> Coefficients {
    let (red, green, blue) = (f64::from(red), f64::from(green), f64::from(blue));
    // `as u8` saturates, which is the clamp strong colors need.
    MODEL.map(|[base, r, g, b]| (base + r * red + g * green + b * blue).round() as u8)
}

/// The color [`encode`] made these coefficients from, or `None` when they
/// belong to a character's own face.
pub fn decode(coefficients: &Coefficients) -> Option<Rgb> {
    // Three equations for three unknowns: coefficients that never clamp and
    // depend on the channels in different ways.
    const EXACT: [usize; 3] = [0, 6, 35];
    let rows = EXACT.map(|index| MODEL[index]);
    let rest = [0, 1, 2].map(|i| f64::from(coefficients[EXACT[i]]) - rows[i][0]);
    let determinant = |column: Option<usize>| {
        let cell = |row: usize, col: usize| {
            if column == Some(col) {
                rest[row]
            } else {
                rows[row][col + 1]
            }
        };
        cell(0, 0) * (cell(1, 1) * cell(2, 2) - cell(1, 2) * cell(2, 1))
            - cell(0, 1) * (cell(1, 0) * cell(2, 2) - cell(1, 2) * cell(2, 0))
            + cell(0, 2) * (cell(1, 0) * cell(2, 1) - cell(1, 1) * cell(2, 0))
    };
    let scale = determinant(None);
    let near = [0, 1, 2].map(|channel| (determinant(Some(channel)) / scale).round() as i32);
    // Each byte is rounded, so the solution is only close.
    const REACH: i32 = 2;
    let around = |center: i32, reach: i32| {
        (center - reach..=center + reach).filter_map(|value| u8::try_from(value).ok())
    };
    around(near[0], REACH)
        .flat_map(|red| around(near[1], REACH).map(move |green| (red, green)))
        .flat_map(|(red, green)| around(near[2], REACH).map(move |blue| [red, green, blue]))
        .filter(|color| encode(*color) == *coefficients)
        .min_by_key(|color| {
            (0..3)
                .map(|channel| (i32::from(color[channel]) - near[channel]).abs())
                .sum::<i32>()
        })
}

/// Whether a color was set, rather than a face made in the game. Colors set
/// before version 0.5.9 had other coefficients, which [`decode`] doesn't know:
/// at least six of them were at either end, which no face made in the game is
/// expected to have.
pub fn is_painted(coefficients: &Coefficients) -> bool {
    let ends = coefficients.iter().filter(|byte| matches!(byte, 0 | 255));
    ends.count() >= 6 || decode(coefficients).is_some()
}

pub fn read() -> SysResult<Coefficients> {
    player::game_data().add_offset(COEFFICIENTS).read()
}

/// Sets the body color for the next loading screen. The game saves it with the
/// character.
pub fn write(coefficients: &Coefficients) -> SysResult {
    player::game_data()
        .add_offset(COEFFICIENTS)
        .write(*coefficients)
}

/// What stays the same about a character. Two of the same name differ in the
/// shape of the face, or had the color of the same preset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Character {
    pub name: String,
    pub shape: Coefficients,
}

pub fn character() -> anyhow::Result<Character> {
    let data = player::game_data()?;
    let name: [u16; 14] = sys::read(data + NAME)?;
    Ok(Character {
        name: decode_name(&name)?,
        shape: sys::read(data + SHAPE)?,
    })
}

fn decode_name(name: &[u16]) -> anyhow::Result<String> {
    let end = name
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(name.len());
    let name = String::from_utf16(&name[..end])?;
    anyhow::ensure!(
        !name.trim().is_empty() && !name.chars().any(char::is_control),
        "Wait for the character name to load"
    );
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn character_keys_stop_at_nul_and_preserve_the_full_name() {
        let name: Vec<_> = "Vale 🌙\0old".encode_utf16().collect();
        assert_eq!(decode_name(&name).unwrap(), "Vale 🌙");
        let full = "0123456789abcd";
        assert_eq!(
            decode_name(&full.encode_utf16().collect::<Vec<_>>()).unwrap(),
            full
        );
    }

    #[test]
    fn incomplete_names_cannot_share_a_backup_key() {
        for name in [&[0; 14][..], &[32, 32, 0], &[0xd800], &[65, 1]] {
            assert!(decode_name(name).is_err());
        }
    }

    #[test]
    fn every_channel_has_its_own_effect() {
        let changed = |color| {
            let (from, to) = (encode([128; 3]), encode(color));
            from.iter().zip(to).filter(|(a, b)| **a != *b).count()
        };
        for color in [[255, 128, 128], [128, 255, 128], [128, 128, 255]] {
            assert!(changed(color) > 25, "{color:?}");
        }
    }

    #[test]
    fn generated_coefficients_give_their_color_back() {
        for red in (0..=255).step_by(15) {
            for green in (0..=255).step_by(15) {
                for blue in (0..=255).step_by(15) {
                    let coefficients = encode([red, green, blue]);
                    let color = decode(&coefficients)
                        .unwrap_or_else(|| panic!("lost {:?}", [red, green, blue]));
                    assert_eq!(encode(color), coefficients);
                    // Neighboring colors may share all 50 bytes.
                    for (color, asked) in color.into_iter().zip([red, green, blue]) {
                        assert!(color.abs_diff(asked) <= 2);
                    }
                }
            }
        }
    }

    #[test]
    fn a_characters_own_face_is_not_a_generated_color() {
        assert_eq!(decode(&[128; 50]), None);
        assert_eq!(decode(&[0; 50]), None);
        assert_eq!(decode(&[255; 50]), None);
        let mut edited = encode([200, 40, 90]);
        edited[10] ^= 1;
        assert_eq!(decode(&edited), None);
    }

    #[test]
    fn colors_of_earlier_versions_are_not_taken_for_faces() {
        let mut face = [120; 50];
        assert!(!is_painted(&face));
        face[..5].fill(255);
        assert!(!is_painted(&face));
        face[5] = 0;
        assert!(is_painted(&face));
        assert!(is_painted(&encode([128; 3])));
    }
}
