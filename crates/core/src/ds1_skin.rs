//! Dark Souls Remastered skin colors: one picked color, or a new random one for
//! every loading screen.
//!
//! The game builds the skin while loading, so a color set now shows after the
//! next load. Each load prepares the color for the one after it.
use crate::config;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub use veyveytool_games::darksouls1::skin::Rgb;
use veyveytool_games::darksouls1::{
    self,
    skin::{self, Character},
};

/// Colors that characters had before their first change, to go back to.
const ORIGINALS: &str = "darksouls1-skin-originals.toml";

#[derive(
    Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize, schemars::JsonSchema,
)]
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
            Self::Red => (340., 375.),
            Self::Orange => (15., 42.),
            Self::Yellow => (42., 70.),
            Self::Green => (70., 160.),
            Self::Cyan => (160., 200.),
            Self::Blue => (200., 255.),
            Self::Violet => (255., 290.),
            Self::Magenta => (290., 340.),
            Self::Warm => (290., 430.),
            Self::Cool => (70., 290.),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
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
            saturation = 0.65 + saturation * 0.35;
            lightness = 0.38 + lightness * 0.3;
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

/// Original coefficients in hex, by [`key`]. Before version 0.5.11 by name only,
/// which doesn't tell whose of two characters with that name it is. The first
/// one that asks gets it.
type Originals = BTreeMap<String, String>;

fn key(character: &Character) -> String {
    format!("{} {}", character.name, to_hex(&character.shape))
}

/// The original color of a character who has another one now.
fn original_of(originals: &Originals, character: &Character) -> Result<Option<skin::Coefficients>> {
    (originals.get(&key(character)))
        .or_else(|| originals.get(&character.name))
        .map(|hex| from_hex(hex))
        .transpose()
}

/// Files `original` under this character, and no longer under the name, where
/// another one of that name would find it.
fn claim(
    game: &mut impl Skin,
    mut originals: Originals,
    character: &Character,
    original: &skin::Coefficients,
) -> Result<()> {
    let hex = to_hex(original);
    let by_name = originals.get(&character.name) == Some(&hex);
    if by_name {
        originals.remove(&character.name);
    }
    if originals.insert(key(character), hex.clone()) != Some(hex) || by_name {
        game.save(&originals)?;
    }
    Ok(())
}

trait Skin {
    fn read(&self) -> Result<(Character, skin::Coefficients)>;
    fn write(&mut self, character: &Character, coefficients: &skin::Coefficients) -> Result<()>;
    fn originals(&self) -> Result<Originals>;
    fn save(&mut self, originals: &Originals) -> Result<()>;
}

struct Game;

impl Skin for Game {
    fn read(&self) -> Result<(Character, skin::Coefficients)> {
        darksouls1::state::snapshot()?.ensure_ready()?;
        Ok((skin::character()?, skin::read()?))
    }

    fn write(&mut self, character: &Character, coefficients: &skin::Coefficients) -> Result<()> {
        // The game can change characters while the backup is being synced.
        ensure!(skin::character()? == *character, "The character changed");
        Ok(skin::write(coefficients)?)
    }

    fn originals(&self) -> Result<Originals> {
        config::load(ORIGINALS)
    }

    fn save(&mut self, originals: &Originals) -> Result<()> {
        config::save(ORIGINALS, originals)
    }
}

/// A loading screen consumes the prepared bytes. Until then we can cancel
/// that write without relying on the backup or converting through RGB.
struct Prepared {
    character: Character,
    original: skin::Coefficients,
    worn: skin::Coefficients,
    next: skin::Coefficients,
}

#[derive(Default)]
pub struct Session {
    prepared: Option<Prepared>,
    due: bool,
}

impl Session {
    /// The color on screen while randomizing, otherwise the next load's color.
    pub fn color(&self, settings: &Settings) -> Option<Rgb> {
        if settings.random
            && let Some(prepared) = &self.prepared
        {
            return skin::decode(&prepared.worn);
        }
        skin::decode(&skin::read().ok()?)
    }

    pub(crate) fn loaded(&mut self) {
        self.prepared = None;
        self.due = true;
    }

    pub(crate) fn poll(&mut self, settings: &Settings) -> Result<()> {
        self.prepare(settings, &mut Game)
    }

    fn prepare(&mut self, settings: &Settings, game: &mut impl Skin) -> Result<()> {
        if std::mem::take(&mut self.due) && settings.random {
            self.paint(game, settings.pick(), true)?;
        }
        Ok(())
    }

    fn paint(&mut self, game: &mut impl Skin, color: Rgb, random: bool) -> Result<()> {
        let (character, current) = game.read()?;
        let originals = game.originals()?;
        // A character may already have a generated color from another install.
        // In that case the first color we see is the only recoverable baseline.
        let original = original_of(&originals, &character)?
            .filter(|saved| *saved == current || skin::is_painted(&current))
            .unwrap_or(current);
        claim(game, originals, &character, &original)?;
        let next = skin::encode(color);
        game.write(&character, &next)?;
        self.due = false;
        self.prepared = random.then(|| {
            let worn = self
                .prepared
                .take()
                .filter(|p| p.character == character && p.next == current)
                .map_or(current, |p| p.worn);
            Prepared {
                character,
                original,
                worn,
                next,
            }
        });
        Ok(())
    }

    fn stop(&mut self, game: &mut impl Skin, original: bool) -> Result<&'static str> {
        self.due = false;
        let prepared = self.prepared.take();
        if !original && prepared.is_none() {
            return Ok("Random skin colors off");
        }
        let (character, current) = game.read()?;
        let prepared = prepared.filter(|p| p.character == character && p.next == current);
        if !original {
            if let Some(prepared) = prepared {
                game.write(&character, &prepared.worn)?;
            }
            return Ok("Random skin colors off");
        }
        if !skin::is_painted(&current) {
            return Ok("Original skin color already set");
        }
        let saved = if let Some(prepared) = prepared {
            prepared.original
        } else if let originals = game.originals()?
            && let Some(saved) = original_of(&originals, &character)?
        {
            claim(game, originals, &character, &saved)?;
            saved
        } else {
            return Ok("Random skin colors off. No saved original for this character.");
        };
        if saved == current {
            return Ok("Random skin colors off. Already at the first saved color.");
        }
        game.write(&character, &saved)?;
        Ok(if skin::is_painted(&saved) {
            "Previous skin color after the next loading screen"
        } else {
            "Original skin color after the next loading screen"
        })
    }

    pub(crate) fn apply(&mut self, action: Action, settings: &mut Settings) -> Result<String> {
        self.apply_with(action, settings, &mut Game)
    }

    fn apply_with(
        &mut self,
        action: Action,
        settings: &mut Settings,
        game: &mut impl Skin,
    ) -> Result<String> {
        action.edit(settings);
        let message = match action {
            Action::Set(color) => {
                self.paint(game, color, false)?;
                format!("Skin color {} after the next loading screen", hex(color))
            }
            Action::Randomize => {
                let color = settings.pick();
                self.paint(game, color, settings.random)?;
                format!("Skin color {} after the next loading screen", hex(color))
            }
            Action::Reload => {
                darksouls1::travel::reload_area()?;
                "Area reloaded".into()
            }
            Action::ToggleRandom if settings.random => {
                self.due = true;
                "New skin color after every loading screen".into()
            }
            Action::Original | Action::ToggleRandom => {
                // A failed restore must not discard the change to the saved switch.
                match self.stop(game, matches!(action, Action::Original)) {
                    Ok(message) => message.into(),
                    Err(error) => {
                        format!("Random skin colors off. Could not restore color: {error:#}")
                    }
                }
            }
            _ => {
                if settings.random && self.prepared.is_some() {
                    self.paint(game, settings.pick(), true)?;
                }
                "Random skin colors updated".into()
            }
        };
        Ok(message)
    }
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

    struct TestSkin {
        name: &'static str,
        shape: u8,
        current: skin::Coefficients,
        file: String,
        fail_save: bool,
        fail_write: bool,
    }

    impl TestSkin {
        fn character(&self) -> Character {
            Character {
                name: self.name.into(),
                shape: [self.shape; 50],
            }
        }

        fn new(current: skin::Coefficients) -> Self {
            Self {
                name: "Vale 🌙",
                shape: 100,
                current,
                file: String::new(),
                fail_save: false,
                fail_write: false,
            }
        }
    }

    impl Skin for TestSkin {
        fn read(&self) -> Result<(Character, skin::Coefficients)> {
            ensure!(!self.name.is_empty(), "Missing name");
            Ok((self.character(), self.current))
        }

        fn write(&mut self, to: &Character, coefficients: &skin::Coefficients) -> Result<()> {
            assert_eq!(*to, self.character());
            ensure!(!self.fail_write, "Write failed");
            self.current = *coefficients;
            Ok(())
        }

        fn originals(&self) -> Result<Originals> {
            Ok(toml::from_str(&self.file)?)
        }

        fn save(&mut self, originals: &Originals) -> Result<()> {
            ensure!(!self.fail_save, "Save failed");
            self.file = toml::to_string_pretty(originals)?;
            Ok(())
        }
    }

    fn random_settings() -> Settings {
        Settings {
            random: true,
            palette: vec![[255, 0, 0]],
            ..Default::default()
        }
    }

    #[test]
    fn manual_changes_restore_the_first_color_after_restart() -> Result<()> {
        for action in [Action::Set([0, 0, 255]), Action::Randomize] {
            for first in [[128; 50], skin::encode([1, 2, 3])] {
                let mut game = TestSkin::new(first);
                let mut settings = random_settings();
                let mut session = Session::default();
                session.apply_with(action, &mut settings, &mut game)?;
                assert_ne!(game.current, first);
                assert_eq!(settings.random, matches!(action, Action::Randomize));
                session.apply_with(Action::Set([0, 255, 0]), &mut settings, &mut game)?;
                assert_eq!(game.originals()?[&key(&game.character())], to_hex(&first));
                Session::default().apply_with(Action::Original, &mut settings, &mut game)?;
                assert_eq!(game.current, first);
            }
        }
        Ok(())
    }

    #[test]
    fn first_background_write_and_rerolls_preserve_the_original() -> Result<()> {
        let mut game = TestSkin::new([123; 50]);
        let mut settings = random_settings();
        let mut session = Session::default();
        session.loaded();
        session.prepare(&settings, &mut game)?;
        let red = skin::encode([255, 0, 0]);
        assert_eq!(game.current, red);
        assert_eq!(
            game.originals()?[&key(&game.character())],
            to_hex(&[123; 50])
        );
        session.loaded();
        session.prepare(&settings, &mut game)?;
        settings.palette = vec![[0, 255, 0]];
        session.apply_with(Action::ToggleVivid, &mut settings, &mut game)?;
        assert_eq!(game.current, skin::encode([0, 255, 0]));
        session.apply_with(Action::Randomize, &mut settings, &mut game)?;
        assert_eq!(session.color(&settings), skin::decode(&red));
        session.apply_with(Action::ToggleRandom, &mut settings, &mut game)?;
        assert!(!settings.random);
        assert_eq!(game.current, red);
        session.apply_with(Action::Original, &mut settings, &mut game)?;
        assert_eq!(game.current, [123; 50]);
        Ok(())
    }

    #[test]
    fn disabling_cancels_the_prepared_color_even_without_the_file() -> Result<()> {
        for action in [Action::ToggleRandom, Action::Original] {
            let mut game = TestSkin::new([127; 50]);
            let mut settings = random_settings();
            let mut session = Session::default();
            session.loaded();
            session.prepare(&settings, &mut game)?;
            let first_random = game.current;
            session.loaded();
            settings.palette = vec![[0, 0, 255]];
            session.prepare(&settings, &mut game)?;
            game.file.clear();
            session.apply_with(action, &mut settings, &mut game)?;
            assert!(!settings.random);
            session.loaded();
            session.prepare(&settings, &mut game)?;
            let expected = match action {
                Action::Original => [127; 50],
                _ => first_random,
            };
            assert_eq!(game.current, expected);
        }
        Ok(())
    }

    #[test]
    fn no_backup_or_changed_character_never_restores_someone_elses_color() -> Result<()> {
        let mut game = TestSkin::new([128; 50]);
        let mut session = Session::default();
        let mut settings = random_settings();
        session.loaded();
        session.prepare(&settings, &mut game)?;
        let current = game.current;
        game.name = "Other";
        session.apply_with(Action::ToggleRandom, &mut settings, &mut game)?;
        assert_eq!(game.current, current);
        settings.random = true;
        let message = session.apply_with(Action::Original, &mut settings, &mut game)?;
        assert!(message.contains("No saved original"));
        assert!(!settings.random);
        assert_eq!(game.current, current);
        Ok(())
    }

    #[test]
    fn characters_of_one_name_keep_their_own_colors() -> Result<()> {
        let mut settings = Settings::default();
        let mut act = |game: &mut TestSkin, action| {
            Session::default().apply_with(action, &mut settings, game)
        };
        let mut game = TestSkin::new([128; 50]);
        act(&mut game, Action::Set([0, 0, 255]))?;
        let first = std::mem::replace(&mut game.current, [120; 50]);
        game.shape = 90;
        act(&mut game, Action::Set([0, 255, 0]))?;
        act(&mut game, Action::Original)?;
        assert_eq!(game.current, [120; 50]);
        (game.current, game.shape) = (first, 100);
        act(&mut game, Action::Original)?;
        assert_eq!(game.current, [128; 50]);
        Ok(())
    }

    #[test]
    fn a_color_saved_by_name_goes_to_the_first_who_asks() -> Result<()> {
        let mut settings = Settings::default();
        let mut act = |game: &mut TestSkin, action| {
            Session::default().apply_with(action, &mut settings, game)
        };
        let painted = skin::encode([0, 0, 255]);
        for first in [Action::Original, Action::Set([9, 9, 9])] {
            let mut game = TestSkin::new(painted);
            game.save(&[(game.name.into(), to_hex(&[128; 50]))].into())?;
            act(&mut game, first)?;
            act(&mut game, Action::Original)?;
            assert_eq!(game.current, [128; 50]);
            (game.current, game.shape) = (painted, 90);
            let message = act(&mut game, Action::Original)?;
            assert!(message.contains("No saved original"));
            assert_eq!(game.current, painted);
        }
        Ok(())
    }

    #[test]
    fn failed_backup_or_missing_name_blocks_the_first_write() {
        let mut settings = random_settings();
        let mut session = Session::default();
        let mut game = TestSkin::new([128; 50]);
        game.fail_save = true;
        session.loaded();
        assert!(session.prepare(&settings, &mut game).is_err());
        assert_eq!(game.current, [128; 50]);
        game.fail_save = false;
        game.name = "";
        assert!(
            session
                .apply_with(Action::Randomize, &mut settings, &mut game)
                .is_err()
        );
        assert!(game.file.is_empty());
        assert_eq!(game.current, [128; 50]);
    }

    #[test]
    fn failed_restores_still_stop_random_changes() -> Result<()> {
        for failure in ["name", "backup", "write"] {
            let mut settings = random_settings();
            let mut session = Session::default();
            let mut game = TestSkin::new([128; 50]);
            session.loaded();
            session.prepare(&settings, &mut game)?;
            match failure {
                "name" => game.name = "",
                "backup" => {
                    session = Session::default();
                    game.file = "broken".into();
                }
                _ => game.fail_write = true,
            }
            let message = session.apply_with(Action::Original, &mut settings, &mut game)?;
            assert!(message.contains("Could not restore"));
            assert!(!settings.random);
            assert!(session.prepared.is_none());
        }
        Ok(())
    }

    #[test]
    fn disabling_before_the_first_poll_needs_no_player() -> Result<()> {
        let mut settings = Settings::default();
        let mut session = Session::default();
        let mut game = TestSkin::new([128; 50]);
        game.name = "";
        session.apply_with(Action::ToggleRandom, &mut settings, &mut game)?;
        session.apply_with(Action::ToggleRandom, &mut settings, &mut game)?;
        assert!(!settings.random && !session.due);
        assert!(game.file.is_empty());
        Ok(())
    }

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
                assert!((0.37..=0.69).contains(&lightness), "{color:?}");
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
