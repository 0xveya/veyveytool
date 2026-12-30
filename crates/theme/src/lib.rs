#![doc = include_str!("../README.md")]
mod color;
mod given;

pub use color::Color;
pub use given::given;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What a color of a theme is for.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    Background,
    /// Panels, the sidebar and cards.
    Surface,
    /// Menus, open lists and tooltips.
    Popup,
    Border,
    Text,
    /// Text that matters less.
    Muted,
    /// What's chosen, on or in focus.
    Accent,
    Good,
    Warning,
    Bad,
    Info,
    /// What hits: the ways of weapons, the times of hits and the odds of attacks.
    Attack,
    Boss,
    /// The player.
    You,
}

impl Role {
    pub const ALL: [(Self, &str); 14] = [
        (Self::Accent, "Accent"),
        (Self::Background, "Background"),
        (Self::Surface, "Panels"),
        (Self::Popup, "Menus"),
        (Self::Border, "Lines"),
        (Self::Text, "Text"),
        (Self::Muted, "Muted text"),
        (Self::Good, "Good"),
        (Self::Warning, "Warning"),
        (Self::Bad, "Bad"),
        (Self::Info, "Info"),
        (Self::Attack, "Attacks"),
        (Self::Boss, "Boss"),
        (Self::You, "You"),
    ];

    /// How much it has to stand out from the background to be read.
    fn least_contrast(self) -> Option<f32> {
        match self {
            Self::Text | Self::Muted => Some(4.5),
            Self::Background | Self::Surface | Self::Popup | Self::Border => None,
            _ => Some(3.),
        }
    }
}

/// A theme as it's kept. Colors that aren't there are the ones of `base`, or
/// come from the others.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    pub name: String,
    /// The given theme it's made from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[schemars(schema_with = "colors_by::<Role>")]
    pub colors: BTreeMap<Role, Color>,
}

/// What a table with a color for some of `K` looks like. The derived one
/// doesn't list names that have a comment.
pub fn colors_by<K: JsonSchema>(generator: &mut SchemaGenerator) -> Schema {
    let names = K::json_schema(generator).to_value();
    let color = generator.subschema_for::<Color>().to_value();
    let each = names["oneOf"].as_array().cloned().unwrap_or(vec![names]);
    let mut properties = serde_json::Map::new();
    for name in &each {
        let list = name["enum"].as_array().into_iter().flatten();
        for known in list
            .chain(name.get("const"))
            .filter_map(|name| name.as_str())
        {
            let mut color = color.clone();
            if let Some(description) = name
                .get("description")
                .filter(|_| name.get("const").is_some())
            {
                color["description"] = description.clone();
            }
            properties.insert(known.to_owned(), color);
        }
    }
    json_schema!({ "type": "object", "properties": properties, "additionalProperties": false })
}

/// Every color of the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub background: Color,
    pub surface: Color,
    /// Cards and switches on a panel.
    pub tile: Color,
    /// Rows and cards under the pointer.
    pub hover: Color,
    pub popup: Color,
    pub popup_hover: Color,
    /// A hairline between rows.
    pub divider: Color,
    pub border: Color,
    pub border_strong: Color,
    pub text: Color,
    pub muted: Color,
    /// What's hardly there: labels of a scale, what isn't known.
    pub faint: Color,
    pub accent: Color,
    /// Text on the accent color.
    pub on_accent: Color,
    pub good: Color,
    pub warning: Color,
    pub bad: Color,
    pub info: Color,
    pub attack: Color,
    pub boss: Color,
    pub you: Color,
}

const BACKGROUND: Color = Color(0x09_090b);
const ACCENT: Color = Color(0xf6_9ac0);

impl Theme {
    /// Reads a theme file, or one that was copied.
    pub fn parse(text: &str) -> Result<Self, String> {
        let theme: Self = toml::from_str(text).map_err(|error| error.message().to_owned())?;
        if theme.name.trim().is_empty() {
            return Err("The theme needs a name".into());
        }
        Ok(theme)
    }

    /// The text of its file, for passing it on too.
    pub fn text(&self) -> Result<String, String> {
        toml::to_string_pretty(self).map_err(|error| error.to_string())
    }

    pub fn is_light(&self) -> bool {
        self.palette().background.is_light()
    }

    pub fn palette(&self) -> Palette {
        let own = |role| self.colors.get(&role).copied();
        let base = (self.base.as_deref()).map_or_else(BTreeMap::new, given::colors);
        let base = |role| base.get(&role).copied();
        // On another background than its base has, everything else goes along.
        let is_moved = own(Role::Background).is_some();
        let kept = |role| own(role).or_else(|| base(role).filter(|_| !is_moved));
        let background = kept(Role::Background).unwrap_or(BACKGROUND);
        let is_light = background.is_light();
        let stands_out = |text: &Color| text.contrast(background) >= 7.;
        let text = kept(Role::Text)
            .or_else(|| base(Role::Text).filter(stands_out))
            .unwrap_or(if is_light {
                Color(0x1b_1a1f)
            } else {
                Color(0xf4_f1f5)
            });
        // Lines and panels are the background with some of the text's color.
        let toward = |share| background.mix(text, share);
        let surface = kept(Role::Surface).unwrap_or(toward(0.035));
        let popup = kept(Role::Popup).unwrap_or(toward(0.115));
        let border = kept(Role::Border).unwrap_or(toward(0.15));
        let signal = |role, color: Color| {
            kept(role).unwrap_or_else(|| {
                let color = base(role).unwrap_or(color);
                color.readable_on(surface, if is_light { 4.5 } else { 3. })
            })
        };
        let accent = signal(Role::Accent, ACCENT);
        let on_accent = [background, text].into_iter().max_by(|a, b| {
            let contrast = |color: &Color| color.contrast(accent);
            contrast(a).total_cmp(&contrast(b))
        });
        Palette {
            background,
            surface,
            tile: surface.mix(text, 0.027),
            hover: surface.mix(text, 0.04),
            popup,
            popup_hover: popup.mix(text, 0.08),
            divider: background.mix(border, 0.57),
            border,
            border_strong: border.mix(text, 0.125),
            text,
            muted: kept(Role::Muted).unwrap_or_else(|| {
                let muted = base(Role::Muted).unwrap_or(toward(0.74));
                let muted = muted.readable_on(surface, 4.5);
                muted.readable_on(popup, 4.5)
            }),
            faint: toward(0.55).readable_on(surface, 3.),
            accent,
            on_accent: on_accent.unwrap_or(background),
            good: signal(Role::Good, Color(0x5c_c98a)),
            warning: signal(Role::Warning, Color(0xf0_c27a)),
            bad: signal(Role::Bad, Color(0xf8_5149)),
            info: signal(Role::Info, Color(0x6c_b6ff)),
            attack: signal(Role::Attack, Color(0xff_963c)),
            boss: signal(Role::Boss, Color(0xd9_7757)),
            you: signal(Role::You, Color(0x6c_b4ee)),
        }
    }

    /// The colors that can't be told well from the panels they're on.
    pub fn hard_to_read(&self) -> Vec<Role> {
        let palette = self.palette();
        let weak = |role: &Role| {
            role.least_contrast().is_some_and(|least| {
                [palette.background, palette.surface]
                    .iter()
                    .any(|back| palette.color(*role).contrast(*back) < least)
            })
        };
        Role::ALL
            .map(|(role, _)| role)
            .into_iter()
            .filter(weak)
            .collect()
    }
}

impl Palette {
    pub fn color(&self, role: Role) -> Color {
        match role {
            Role::Background => self.background,
            Role::Surface => self.surface,
            Role::Popup => self.popup,
            Role::Border => self.border,
            Role::Text => self.text,
            Role::Muted => self.muted,
            Role::Accent => self.accent,
            Role::Good => self.good,
            Role::Warning => self.warning,
            Role::Bad => self.bad,
            Role::Info => self.info,
            Role::Attack => self.attack,
            Role::Boss => self.boss,
            Role::You => self.you,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_needs_only_a_name() {
        let theme = Theme::parse("name = \"Mine\"").unwrap();
        let (own, rose) = (theme.palette(), given()[0].palette());
        assert_eq!((own.background, own.accent), (rose.background, rose.accent));
        assert_eq!(theme.hard_to_read(), []);
        assert!(Theme::parse("name = \" \"").is_err());
        assert!(Theme::parse("name = \"a\"\n[colors]\nbackgroud = \"#000000\"").is_err());
    }

    #[test]
    fn colors_come_back_from_the_file() {
        let text = "name = \"Mine\"\n[colors]\nbackground = \"#ffffff\"\naccent = \"#ff0000\"\n";
        let theme = Theme::parse(text).unwrap();
        assert!(theme.is_light());
        assert_eq!(theme.palette().accent, Color(0xff_0000));
        assert_eq!(Theme::parse(&theme.text().unwrap()).unwrap(), theme);
    }

    #[test]
    fn what_isnt_changed_is_from_the_base() {
        for given in given() {
            let mut mine = Theme {
                name: "Mine".into(),
                base: Some(given.name.clone()),
                ..Theme::default()
            };
            assert_eq!(mine.palette(), given.palette(), "{}", given.name);
            // On the other side of light and dark it can still be read.
            for background in [
                Color::WHITE,
                Color(0xf0_e8d8),
                Color(0x20_2030),
                Color::BLACK,
            ] {
                mine.colors.insert(Role::Background, background);
                assert_eq!(mine.hard_to_read(), [], "{} on {background}", given.name);
            }
        }
    }

    #[test]
    fn everything_can_be_read_in_the_given_themes() {
        for theme in given() {
            assert_eq!(theme.hard_to_read(), [], "{}", theme.name);
            let palette = theme.palette();
            for (text, back) in [
                (palette.text, palette.popup_hover),
                (palette.text, palette.hover),
                (palette.muted, palette.popup),
                (palette.on_accent, palette.accent),
            ] {
                let contrast = text.contrast(back);
                assert!(
                    contrast >= 4.5,
                    "{}: {text} on {back}: {contrast}",
                    theme.name
                );
            }
        }
    }

    #[test]
    fn a_color_like_its_background_is_told() {
        let mut theme = given().swap_remove(0);
        theme.colors.insert(Role::Text, Color(0x20_2020));
        assert_eq!(theme.hard_to_read()[..1], [Role::Text]);
    }

    #[test]
    fn names_are_there_once() {
        let mut names: Vec<_> = given().into_iter().map(|theme| theme.name).collect();
        names.sort();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count);
    }
}
