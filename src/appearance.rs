use crate::config;
use iced::{Color, Theme};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Appearance {
    #[default]
    Rose,
    Amber,
    Ice,
}

#[derive(Default, Deserialize, Serialize)]
struct Settings {
    appearance: Appearance,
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

    pub fn load() -> anyhow::Result<Self> {
        Ok(config::load::<Settings>("appearance.toml")?.appearance)
    }

    pub fn save(self) -> anyhow::Result<()> {
        config::save("appearance.toml", &Settings { appearance: self })
    }

    pub fn theme(self) -> Theme {
        let primary = match self {
            Self::Rose => Color::from_rgb8(246, 154, 192),
            Self::Amber => Color::from_rgb8(246, 199, 133),
            Self::Ice => Color::from_rgb8(156, 206, 248),
        };
        Theme::custom(
            "Veyveytool",
            iced::theme::Palette {
                background: Color::from_rgb8(12, 12, 14),
                text: Color::from_rgb8(242, 239, 241),
                primary,
                success: Color::from_rgb8(143, 212, 177),
                warning: Color::from_rgb8(242, 204, 136),
                danger: Color::from_rgb8(255, 128, 140),
            },
        )
    }
}
