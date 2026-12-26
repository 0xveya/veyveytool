use crate::config;
use serde::{Deserialize, Serialize};
use veyveytool_theme::Theme;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Appearance {
    #[default]
    Rose,
    Amber,
    Ice,
}

/// How large the interface is, in percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(from = "u16", into = "u16")]
pub struct Scale(u16);

impl Scale {
    const STEPS: [u16; 11] = [60, 70, 80, 90, 100, 110, 125, 150, 175, 200, 250];

    pub fn percent(self) -> u16 {
        self.0
    }

    pub fn larger(self) -> Option<Self> {
        Self::STEPS
            .into_iter()
            .find(|step| *step > self.0)
            .map(Self)
    }

    pub fn smaller(self) -> Option<Self> {
        (Self::STEPS.into_iter().rev())
            .find(|step| *step < self.0)
            .map(Self)
    }

    pub fn save(self) -> anyhow::Result<()> {
        let settings = Settings {
            scale: self,
            ..config::load(FILE)?
        };
        config::save(FILE, &settings)
    }
}

impl Default for Scale {
    fn default() -> Self {
        Self(100)
    }
}

/// A size from the settings file, which may say anything.
impl From<u16> for Scale {
    fn from(percent: u16) -> Self {
        let [smallest, .., largest] = Self::STEPS;
        Self(percent.clamp(smallest, largest))
    }
}

impl From<Scale> for u16 {
    fn from(scale: Scale) -> Self {
        scale.0
    }
}

pub(crate) const FILE: &str = "appearance.toml";

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Settings {
    appearance: Appearance,
    scale: Scale,
}

/// The stored accent color and size.
pub fn load() -> anyhow::Result<(Appearance, Scale)> {
    let settings: Settings = config::load(FILE)?;
    Ok((settings.appearance, settings.scale))
}

impl Appearance {
    pub const ALL: [Self; 3] = [Self::Rose, Self::Amber, Self::Ice];

    pub fn label(self) -> &'static str {
        match self {
            Self::Rose => "Rose",
            Self::Amber => "Amber",
            Self::Ice => "Ice",
        }
    }

    pub fn save(self) -> anyhow::Result<()> {
        let settings = Settings {
            appearance: self,
            ..config::load(FILE)?
        };
        config::save(FILE, &settings)
    }

    pub fn theme(self) -> Theme {
        let mut themes = veyveytool_theme::given().into_iter();
        let theme = themes.find(|theme| theme.name == self.label());
        theme.unwrap_or_default()
    }

    pub fn accent(self) -> u32 {
        self.theme().palette().accent.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_step_between_the_ends() {
        let all = std::iter::successors(Some(Scale(60)), |scale| scale.larger());
        assert_eq!(all.map(Scale::percent).collect::<Vec<_>>(), Scale::STEPS);
        assert_eq!(Scale(60).smaller(), None);
        assert_eq!(Scale(110).smaller(), Some(Scale::default()));
        // Between two steps, from an edited file.
        assert_eq!(Scale(115).larger(), Some(Scale(125)));
    }

    #[test]
    fn settings_keep_working_without_a_size_or_with_an_absurd_one() {
        let read = |text| toml::from_str::<Settings>(text).unwrap();
        assert_eq!(read("appearance = \"ice\"").scale, Scale::default());
        assert_eq!(read("scale = 9000").scale, Scale(250));
        assert_eq!(read("scale = 0").scale, Scale(60));
    }
}
