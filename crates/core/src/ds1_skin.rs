//! Dark Souls Remastered skin colors: one picked color, or a new random one for
//! every loading screen (a port of goofball564's DSSkinColorRandomizer).
//!
//! The game builds the skin while loading, so a color set now shows after the
//! next load. The original script rewrites it all the time to have a fresh one
//! ready for that; here each load prepares the color for the one after it.
use crate::config;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub use veyveytool_games::darksouls1::skin::Rgb;
use veyveytool_games::darksouls1::{self, skin};

/// Colors that characters had before their first change, to go back to.
const ORIGINALS: &str = "darksouls1-skin-originals.toml";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Hue {
    Red,
    Orange,
    Yellow,
    Green,
    Cyan,
    Blue,
    Violet,
    Magenta,
    Warm,
    Cool,
}

impl Hue {
    pub const ALL: [Self; 10] = [
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Cyan,
        Self::Blue,
        Self::Violet,
        Self::Magenta,
        Self::Warm,
        Self::Cool,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Red => "Red and pink",
            Self::Orange => "Orange",
            Self::Yellow => "Yellow",
            Self::Green => "Green",
            Self::Cyan => "Cyan",
            Self::Blue => "Blue",
            Self::Violet => "Violet",
            Self::Magenta => "Magenta",
            Self::Warm => "Warm colors",
            Self::Cool => "Cool colors",
        }
    }

    /// Degrees on the color wheel; past 360 wraps around to red.
    fn range(self) -> (f64, f64) {
        match self {
            Self::Red => (345., 375.),
            Self::Orange => (30., 40.),
            Self::Yellow => (45., 65.),
            Self::Green => (80., 140.),
            Self::Cyan => (150., 200.),
            Self::Blue => (210., 260.),
            Self::Violet => (265., 275.),
            Self::Magenta => (280., 315.),
            Self::Warm => (345., 420.),
            Self::Cool => (90., 315.),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// A new random color for every loading screen.
    pub random: bool,
    /// Leave out dark and washed-out colors.
    pub vivid: bool,
    /// Hues to stay within; empty means any.
    pub hues: BTreeSet<Hue>,
    /// Random picks only from these colors; empty means any color.
    pub palette: Vec<Rgb>,
}

impl Settings {
    /// The next random color under these settings.
    pub fn pick(&self) -> Rgb {
        if !self.palette.is_empty() {
            return self.palette[fastrand::usize(..self.palette.len())];
        }
        let hues: Vec<Hue> = self.hues.iter().copied().collect();
        let (low, high) = if hues.is_empty() {
            (0., 360.)
        } else {
            hues[fastrand::usize(..hues.len())].range()
        };
        let hue = low + fastrand::f64() * (high - low);
        let (mut saturation, mut lightness) = (fastrand::f64(), fastrand::f64());
        if self.vivid {
            lightness = 0.4 + lightness * 0.5;
            // Half saturation is enough at medium lightness; toward either end
            // only full saturation still reads as a color.
            let least = if lightness > 0.5 {
                0.5 + (lightness - 0.5) * (0.5 / 0.4)
            } else {
                0.5 + (0.5 - lightness) * (0.5 / 0.1)
            };
            saturation = least + saturation * (1. - least);
        }
        from_hsl(hue % 360., saturation, lightness)
    }
}

fn from_hsl(hue: f64, saturation: f64, lightness: f64) -> Rgb {
    let chroma = (1. - (2. * lightness - 1.).abs()) * saturation;
    let second = chroma * (1. - ((hue / 60.) % 2. - 1.).abs());
    let base = lightness - chroma / 2.;
    let channels = match hue as u32 / 60 {
        0 => [chroma, second, 0.],
        1 => [second, chroma, 0.],
        2 => [0., chroma, second],
        3 => [0., second, chroma],
        4 => [second, 0., chroma],
        _ => [chroma, 0., second],
    };
    channels.map(|channel| ((channel + base) * 255.).round() as u8)
}

pub fn hex([red, green, blue]: Rgb) -> String {
    format!("#{red:02X}{green:02X}{blue:02X}")
}

pub fn parse(text: &str) -> Result<Rgb> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    ensure!(
        digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "Write the color as six hex digits, for example ff00ff"
    );
    let [_, red, green, blue] = u32::from_str_radix(digits, 16)?.to_be_bytes();
    Ok([red, green, blue])
}

#[derive(Clone, Copy, Debug)]
pub enum Action {
    /// Keep one color. Stops the random changes.
    Set(Rgb),
    /// One random color.
    Randomize,
    /// Give the character its own color back. Stops the random changes.
    Original,
    /// Load the area again where the player stands, to show the color.
    Reload,
    ToggleRandom,
    ToggleVivid,
    ToggleHue(Hue),
    AnyHue,
    AddToPalette(Rgb),
    RemoveFromPalette(Rgb),
}

impl Action {
    pub(crate) fn needs_player(self) -> bool {
        matches!(
            self,
            Self::Set(_) | Self::Randomize | Self::Original | Self::Reload
        )
    }

    /// The change to the saved settings.
    pub fn edit(self, settings: &mut Settings) {
        match self {
            Self::Set(_) | Self::Original => settings.random = false,
            Self::Randomize | Self::Reload => {}
            Self::ToggleRandom => settings.random = !settings.random,
            Self::ToggleVivid => settings.vivid = !settings.vivid,
            Self::ToggleHue(hue) => {
                if !settings.hues.remove(&hue) {
                    settings.hues.insert(hue);
                }
            }
            Self::AnyHue => settings.hues.clear(),
            Self::AddToPalette(color) => {
                if !settings.palette.contains(&color) {
                    settings.palette.push(color);
                }
            }
            Self::RemoveFromPalette(color) => settings.palette.retain(|other| *other != color),
        }
    }
}

/// Random colors while attached. The game's memory already holds the next
/// one, so the one on screen is remembered here.
#[derive(Default)]
pub struct Session {
    worn: Option<Rgb>,
    /// The next random color still has to be written.
    due: bool,
}

impl Session {
    /// The color of the character: on screen with random changes, otherwise
    /// the one set for the next load. `None` for its own.
    pub fn color(&self, settings: &Settings) -> Option<Rgb> {
        if settings.random && !self.due {
            self.worn
        } else {
            skin::decode(&skin::read().ok()?)
        }
    }

    /// The game just built the character from the color in memory.
    pub(crate) fn loaded(&mut self) {
        self.due = true;
    }

    /// Prepares the next random color once per load.
    pub(crate) fn poll(&mut self, settings: &Settings) -> Result<()> {
        if std::mem::take(&mut self.due) && settings.random {
            self.worn = skin::decode(&skin::read()?);
            paint(settings.pick())?;
        }
        Ok(())
    }

    /// Returns the status message.
    pub(crate) fn apply(&mut self, action: Action, settings: &mut Settings) -> Result<String> {
        let message = match action {
            Action::Set(color) => {
                paint(color)?;
                format!("Skin color {} after the next loading screen", hex(color))
            }
            Action::Randomize => {
                let color = settings.pick();
                paint(color)?;
                format!("Skin color {} after the next loading screen", hex(color))
            }
            Action::Original => {
                restore()?;
                "Original skin color after the next loading screen".into()
            }
            Action::Reload => {
                darksouls1::travel::reload_area()?;
                "Area reloaded".into()
            }
            Action::ToggleRandom if settings.random => {
                // Keep the color on screen instead of the prepared one.
                if !self.due && darksouls1::is_player_loaded() {
                    match self.worn {
                        Some(color) => paint(color)?,
                        None => restore()?,
                    }
                }
                "Random skin colors off".into()
            }
            Action::ToggleRandom => {
                self.due = true;
                "New skin color after every loading screen".into()
            }
            _ => "Random skin colors updated".into(),
        };
        action.edit(settings);
        if settings.random && !matches!(action, Action::Reload | Action::ToggleRandom) {
            // The prepared color may no longer fit the choices.
            if !self.due && !matches!(action, Action::Randomize) && darksouls1::is_player_loaded() {
                paint(settings.pick())?;
            }
        }
        Ok(message)
    }
}

/// Original coefficients in hex, by character name.
type Originals = BTreeMap<String, String>;

/// Colors the character, first noting its own color when it still has it. The
/// game saves the new color with the character, so the note is on disk.
pub(crate) fn paint(color: Rgb) -> Result<()> {
    let current = skin::read()?;
    if skin::decode(&current).is_none() {
        let mut originals: Originals = config::load(ORIGINALS)?;
        let saved = to_hex(&current);
        let name = skin::character_name()?;
        if originals.get(&name) != Some(&saved) {
            originals.insert(name, saved);
            config::save(ORIGINALS, &originals)?;
        }
    }
    Ok(skin::write(&skin::encode(color))?)
}

fn restore() -> Result<()> {
    if skin::decode(&skin::read()?).is_none() {
        return Ok(());
    }
    let originals: Originals = config::load(ORIGINALS)?;
    let saved = originals
        .get(&skin::character_name()?)
        .context("This character's original skin color was not recorded")?;
    Ok(skin::write(&from_hex(saved)?)?)
}

fn to_hex(coefficients: &skin::Coefficients) -> String {
    coefficients
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn from_hex(text: &str) -> Result<skin::Coefficients> {
    let mut coefficients = [0; 50];
    ensure!(
        text.len() == 100 && text.is_ascii(),
        "The saved original skin color is damaged"
    );
    for (index, byte) in coefficients.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16)
            .context("The saved original skin color is damaged")?;
    }
    Ok(coefficients)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hue([red, green, blue]: Rgb) -> f64 {
        let [r, g, b] = [red, green, blue].map(f64::from);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let span = max - min;
        let sector = if max == r {
            ((g - b) / span).rem_euclid(6.)
        } else if max == g {
            (b - r) / span + 2.
        } else {
            (r - g) / span + 4.
        };
        sector * 60.
    }

    #[test]
    fn hsl_corners() {
        assert_eq!(from_hsl(0., 1., 0.5), [255, 0, 0]);
        assert_eq!(from_hsl(60., 1., 0.5), [255, 255, 0]);
        assert_eq!(from_hsl(120., 1., 0.5), [0, 255, 0]);
        assert_eq!(from_hsl(240., 1., 0.5), [0, 0, 255]);
        assert_eq!(from_hsl(300., 1., 0.5), [255, 0, 255]);
        assert_eq!(from_hsl(77., 0., 1.), [255, 255, 255]);
    }

    #[test]
    fn random_colors_stay_in_the_chosen_hues_and_vivid_range() {
        for range in Hue::ALL {
            let settings = Settings {
                vivid: true,
                hues: [range].into(),
                ..Default::default()
            };
            let (low, high) = range.range();
            for _ in 0..500 {
                let color = settings.pick();
                let (max, min) = (color.iter().max().unwrap(), color.iter().min().unwrap());
                let lightness = (f64::from(*max) + f64::from(*min)) / 510.;
                assert!((0.39..=0.91).contains(&lightness), "{color:?}");
                // Rounding to bytes moves the hue of pale colors slightly.
                let hue = hue(color);
                assert!(
                    [hue, hue + 360.]
                        .iter()
                        .any(|hue| (low - 3.0..=high + 3.0).contains(hue)),
                    "{range:?} gave {color:?} at {hue}"
                );
            }
        }
    }

    #[test]
    fn a_palette_replaces_random_colors() {
        let mut settings = Settings::default();
        Action::AddToPalette([1, 2, 3]).edit(&mut settings);
        Action::AddToPalette([1, 2, 3]).edit(&mut settings);
        assert_eq!(settings.palette, [[1, 2, 3]]);
        assert_eq!(settings.pick(), [1, 2, 3]);
        Action::RemoveFromPalette([1, 2, 3]).edit(&mut settings);
        assert!(settings.palette.is_empty());
    }

    #[test]
    fn settings_and_originals_round_trip() {
        let mut settings = crate::ds1_practice::Settings::default();
        settings.skin = Settings {
            random: true,
            vivid: true,
            hues: [Hue::Red, Hue::Cool].into(),
            palette: vec![[255, 0, 255]],
        };
        let text = toml::to_string(&settings).unwrap();
        let restored: crate::ds1_practice::Settings = toml::from_str(&text).unwrap();
        assert_eq!(restored.skin, settings.skin);

        let coefficients = skin::encode([12, 200, 90]);
        assert_eq!(from_hex(&to_hex(&coefficients)).unwrap(), coefficients);
        assert!(from_hex("ff").is_err());
    }

    #[test]
    fn colors_parse_with_and_without_a_hash() {
        assert_eq!(parse("#ff00A0").unwrap(), [255, 0, 160]);
        assert_eq!(hex(parse("0a0b0c").unwrap()), "#0A0B0C");
        assert!(parse("#fff").is_err() && parse("+12345").is_err());
    }
}
