use crate::config;
use serde::{Deserialize, Serialize};

/// How large the interface is, in percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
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

#[derive(Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(default)]
pub(crate) struct Settings {
    /// The name of the theme.
    #[schemars(extend("x-lua" = "theme"))]
    appearance: String,
    scale: Scale,
}

/// The name of the chosen theme, and the size.
pub fn load() -> anyhow::Result<(String, Scale)> {
    let settings: Settings = config::load(FILE)?;
    Ok((settings.appearance, settings.scale))
}

/// The same as they are now, with the layer from now instead of `before`.
pub fn load_again(
    theme: &str,
    scale: Scale,
    before: &config::Layer,
) -> anyhow::Result<(String, Scale)> {
    let settings = Settings {
        appearance: theme.to_owned(),
        scale,
    };
    let settings = config::load_again(FILE, &settings, before)?;
    Ok((settings.appearance, settings.scale))
}

/// With the theme by the name it has in the app, or none if it's the usual one.
pub(crate) fn to_export() -> anyhow::Result<toml::Table> {
    let mut settings: Settings = config::load(FILE)?;
    let given = veyveytool_theme::given();
    let known = given.iter().position(|theme| {
        settings.appearance.is_empty() || theme.name.eq_ignore_ascii_case(&settings.appearance)
    });
    match known {
        Some(0) => settings.appearance.clear(),
        Some(at) => settings.appearance.clone_from(&given[at].name),
        None => {}
    }
    Ok(toml::Table::try_from(settings)?)
}

pub(crate) fn save_theme(name: &str) -> anyhow::Result<()> {
    let settings = Settings {
        appearance: name.to_owned(),
        ..config::load(FILE)?
    };
    config::save(FILE, &settings)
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
        assert_eq!(read("appearance = \"ice\"").appearance, "ice");
        assert_eq!(read("scale = 9000").scale, Scale(250));
        assert_eq!(read("scale = 0").scale, Scale(60));
    }
}
