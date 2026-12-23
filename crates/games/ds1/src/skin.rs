//! Body color of the player character.
//!
//! The game keeps no RGB value for it: the color comes from 50 face-texture
//! coefficients in the player's data. The game turns them into a texture when it
//! builds the character, so a change shows after the next loading screen.
use {
    crate::player,
    veyveytool_memory::{address::ChainReadExt, sys::sys_error::SysResult},
};

/// Red, green, blue.
pub type Rgb = [u8; 3];
/// The character's 50 coefficients, one byte each.
pub type Coefficients = [u8; 50];

const COEFFICIENTS: u64 = 0x512;
const NAME: u64 = 0xa8;

/// `[base, red, green, blue]` per coefficient: `base + red * r + ...`, rounded
/// and clamped to a byte.
///
/// AndrovT's Color Picker network, as published in goofball564's
/// DSSkinColorRandomizer. Its three layers have no activation function, so they
/// multiply out to this one affine map with identical results.
#[rustfmt::skip]
const MODEL: [[f64; 4]; 50] = [
    [17.47440307, 0.044873477, 0.349916623, 0.140027079],
    [203.902711869, -0.600127632, -0.300193059, 0.685067048],
    [278.878469107, -1.092750703, 0.977448157, -0.475369768],
    [60.458959565, 0.644620615, 0.019066455, 0.054638236],
    [253.567537224, -0.622988371, 0.749755625, -0.365595346],
    [146.387815839, 0.104168456, -0.282804266, 0.402652282],
    [39.34722539, 0.265754424, -0.765215421, 0.828413444],
    [90.637351641, -0.088420973, 0.841766589, -0.620080895],
    [263.021226046, -0.004320614, 0.145652413, -0.078867975],
    [197.532589899, 0.218102516, -0.539594559, 0.353478484],
    [74.363450734, 0.315663614, -0.697530736, 0.589000263],
    [39.199870105, -0.326684371, 1.522637669, -0.704597179],
    [57.772232638, -0.14029851, 1.623159806, -0.469136771],
    [-163.994571452, 1.372082647, 0.428906945, -0.160557388],
    [184.898354971, 0.349483582, -1.183865201, 0.645450137],
    [77.07071933, -0.325613938, 0.172357366, 0.530099164],
    [151.483597202, 0.549880358, -0.256100988, 0.235655739],
    [220.111767883, -0.692972145, 1.408061645, -0.293641101],
    [258.970651881, 0.202852926, -0.19860361, -0.208177043],
    [130.16126497, -0.015096015, 0.680511845, -0.083694385],
    [41.280412067, 0.06456682, -0.020620616, 0.820339728],
    [-18.450931417, -1.013864641, 2.26869574, -0.307141637],
    [34.341831549, 0.680184861, 0.062106951, 0.285317542],
    [135.633144722, -0.166637894, 0.639766161, 0.116330159],
    [236.627883717, 0.215106689, -0.770018387, 0.755749882],
    [169.02246644, 0.21355401, -0.294237546, 0.396679204],
    [7.674912399, -1.120989784, 1.139972474, 0.09736274],
    [275.817321247, -0.089098917, 0.075737883, -0.039329695],
    [60.602631849, 1.994584176, 0.07992283, 0.487509282],
    [464.545496888, -1.070293957, -1.521918969, 0.526157377],
    [0.256761415, -0.305124725, 1.230796973, -0.183719324],
    [179.841809373, -0.330869604, 0.595541545, -0.041895596],
    [90.018100998, -0.122093574, 0.971924695, -0.091762184],
    [-10.557814215, -0.203560013, 1.073148144, 0.152368201],
    [93.960489543, 0.116512184, 1.249650835, -0.434481059],
    [211.902174216, -0.198474354, 0.342338573, 0.047412724],
    [12.149533827, 0.025265429, 0.596717242, 0.554416987],
    [226.027621182, -0.940669507, 0.842663789, 0.190760972],
    [60.942244975, 0.044426978, 0.482845936, 0.010377628],
    [168.98874129, -0.209263792, 0.294902723, 1.578581453],
    [8.436846114, -1.123004323, 2.143093372, -0.361309509],
    [34.572039949, -0.047623695, 1.136582227, -0.068362122],
    [64.369351233, 1.902334149, 0.0271303, -0.165244476],
    [266.183000391, 0.058927775, -0.092454457, 0.045918196],
    [-31.955404903, -0.234175175, 0.907136027, 1.026291011],
    [108.698111736, -0.177503797, 0.640938029, 0.707139157],
    [-2.684479272, -0.670121364, 1.410006653, 1.155065998],
    [284.034104836, -0.087705024, -0.020163336, 0.011350117],
    [145.173885841, -0.050214753, 1.109262156, -0.459981679],
    [5.161360517, -0.768479416, 1.762010585, -0.058539119],
];

/// The coefficients that give the body this color.
pub fn encode([red, green, blue]: Rgb) -> Coefficients {
    let (red, green, blue) = (f64::from(red), f64::from(green), f64::from(blue));
    // `as u8` saturates, which is the clamp the network's output needs.
    MODEL.map(|[base, r, g, b]| (base + r * red + g * green + b * blue).round() as u8)
}

/// The color [`encode`] made these coefficients from, or `None` when they
/// belong to a character's own face.
pub fn decode(coefficients: &Coefficients) -> Option<Rgb> {
    // The only coefficients that never clamp: three equations, three unknowns.
    const EXACT: [usize; 3] = [0, 3, 38];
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
    // Each byte is rounded, so the solution is only close; blue has the
    // weakest say in these three and drifts the most.
    let around = |center: i32, reach: i32| {
        (center - reach..=center + reach).filter_map(|value| u8::try_from(value).ok())
    };
    around(near[0], 2)
        .flat_map(|red| around(near[1], 2).map(move |green| (red, green)))
        .flat_map(|(red, green)| around(near[2], 8).map(move |blue| [red, green, blue]))
        .filter(|color| encode(*color) == *coefficients)
        .min_by_key(|color| {
            (0..3)
                .map(|channel| (i32::from(color[channel]) - near[channel]).abs())
                .sum::<i32>()
        })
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

pub fn character_name() -> anyhow::Result<String> {
    let name: [u16; 14] = player::game_data().add_offset(NAME).read()?;
    decode_name(&name)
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

    /// Outputs of the original three-layer network.
    #[rustfmt::skip]
    const REFERENCE: [(Rgb, Coefficients); 5] = [
        ([255, 0, 0], [29, 51, 0, 225, 95, 173, 107, 68, 255, 253, 155, 0, 22, 186, 255, 0, 255, 43, 255, 126, 58, 0, 208, 93, 255, 223, 0, 253, 255, 192, 0, 95, 59, 0, 124, 161, 19, 0, 72, 116, 0, 22, 255, 255, 0, 63, 0, 255, 132, 0]),
        ([0, 0, 255], [53, 255, 158, 74, 160, 249, 251, 0, 243, 255, 225, 0, 0, 0, 255, 212, 212, 145, 206, 109, 250, 0, 107, 165, 255, 255, 33, 255, 185, 255, 0, 169, 67, 28, 0, 224, 154, 255, 64, 255, 0, 17, 22, 255, 230, 255, 255, 255, 28, 0]),
        ([128, 128, 128], [86, 176, 203, 152, 223, 175, 81, 108, 255, 202, 101, 102, 188, 46, 161, 125, 219, 255, 233, 205, 152, 103, 166, 211, 255, 209, 23, 255, 255, 200, 95, 208, 187, 120, 213, 236, 163, 238, 130, 255, 93, 165, 255, 255, 186, 255, 240, 255, 222, 125]),
        ([255, 0, 255], [65, 226, 0, 239, 1, 255, 255, 0, 242, 255, 255, 0, 0, 145, 255, 129, 255, 0, 255, 105, 255, 0, 255, 123, 255, 255, 0, 243, 255, 255, 0, 85, 35, 0, 13, 173, 160, 35, 75, 255, 0, 5, 255, 255, 170, 244, 121, 255, 15, 0]),
        ([17, 201, 94], [102, 198, 255, 80, 255, 129, 0, 200, 255, 126, 0, 255, 255, 0, 14, 156, 132, 255, 203, 255, 115, 255, 85, 255, 157, 151, 227, 255, 156, 190, 225, 255, 255, 216, 255, 255, 185, 255, 160, 255, 255, 255, 87, 253, 243, 255, 255, 255, 255, 255]),
    ];

    #[test]
    fn colors_match_the_original_network() {
        for (color, coefficients) in REFERENCE {
            assert_eq!(encode(color), coefficients, "{color:?}");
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
                    assert!(color[0].abs_diff(red) <= 2 && color[1].abs_diff(green) <= 2);
                    assert!(color[2].abs_diff(blue) <= 8);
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
}
