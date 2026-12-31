#![doc = include_str!("../README.md")]
mod given;
mod store;

pub use given::GIVEN;
pub use store::{Looks, NAME_LENGTH};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

/// The words for a choice in a look, in the order they're offered.
macro_rules! words {
    ($(#[$about:meta])* $name:ident { $($(#[$each:meta])* $word:ident = $label:literal,)* }) => {
        $(#[$about])*
        #[derive(
            Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema,
        )]
        #[serde(rename_all = "kebab-case")]
        pub enum $name {
            $($(#[$each])* $word,)*
        }

        impl $name {
            pub const ALL: &[Self] = &[$(Self::$word,)*];

            pub fn label(self) -> &'static str {
                match self {
                    $(Self::$word => $label,)*
                }
            }
        }
    };
}

words! {
    /// Something that's on or off.
    Switch {
        #[default]
        Tile = "Tile",
        /// The name, and a toggle at the end of the line.
        Right = "Toggle on the right",
        Left = "Toggle on the left",
        Checkbox = "Checkbox",
        /// As wide as its name, and pressed while it's on.
        Button = "Button",
    }
}

words! {
    Number {
        /// To type in. Attributes have − and + as well.
        #[default]
        Field = "Field",
        /// Only where it's known how far it goes, otherwise a field.
        Slider = "Slider",
        Stepper = "− value +",
        FieldSlider = "Field and slider",
    }
}

words! {
    /// Something that happens once.
    Press {
        #[default]
        Tile = "Tile",
        Button = "Button",
        /// A whole line to click.
        Row = "Row",
        Link = "Link",
    }
}

words! {
    /// One of several. Many or long ones are always a dropdown.
    Choice {
        #[default]
        Dropdown = "Dropdown",
        Segments = "Segments",
        Radio = "List",
    }
}

words! {
    /// What is around a group.
    Around {
        /// A card for each boss and place on Events, nothing elsewhere.
        #[default]
        Auto = "Automatic",
        Plain = "Nothing",
        Card = "Card",
        Outline = "Outline",
    }
}

words! {
    /// How a control shows that it's on.
    Mark {
        #[default]
        Lit = "Lights up",
        Dot = "Dot",
        /// Its toggle, box or color says it.
        Control = "Only the control",
    }
}

/// How controls are drawn and laid out. Sizes are in pixels at 100 %.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct Look {
    pub switch: Switch,
    pub number: Number,
    pub press: Press,
    pub choice: Choice,
    /// How many controls are beside each other, 0 for as many as fit.
    pub columns: u8,
    /// Numbers share lines like everything else.
    pub numbers_beside: bool,
    /// How wide a control wants to be. With as many as fit, they grow to fill
    /// the line; otherwise it's the most they get.
    pub width: u16,
    pub height: u16,
    /// Between controls. Groups are further apart.
    pub space: u16,
    pub around: Around,
    pub titles: bool,
    pub on: Mark,
    /// Shows the global hotkey of a control that has one.
    pub hotkeys: bool,
    pub radius: u16,
    pub text: u16,
}

impl Default for Look {
    fn default() -> Self {
        GIVEN[0].1
    }
}

impl Look {
    pub const COLUMNS: RangeInclusive<u8> = 0..=6;
    pub const WIDTHS: RangeInclusive<u16> = 80..=640;
    pub const HEIGHTS: RangeInclusive<u16> = 22..=60;
    pub const SPACES: RangeInclusive<u16> = 0..=20;
    pub const RADII: RangeInclusive<u16> = 0..=20;
    pub const TEXTS: RangeInclusive<u16> = 11..=20;

    /// With sizes a page still works with, as a file may say anything.
    #[must_use]
    pub fn checked(self) -> Self {
        fn within<T: Ord + Copy>(value: T, range: RangeInclusive<T>) -> T {
            value.clamp(*range.start(), *range.end())
        }
        Self {
            columns: within(self.columns, Self::COLUMNS),
            width: within(self.width, Self::WIDTHS),
            height: within(self.height, Self::HEIGHTS),
            space: within(self.space, Self::SPACES),
            radius: within(self.radius, Self::RADII),
            text: within(self.text, Self::TEXTS),
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_needs_only_what_is_different() {
        let look: Look = toml::from_str("switch = 'left'\ncolumns = 1").unwrap();
        let expected = Look {
            switch: Switch::Left,
            columns: 1,
            ..Look::default()
        };
        assert_eq!(look, expected);
        assert!(toml::from_str::<Look>("switch = 'lever'").is_err());
        assert!(toml::from_str::<Look>("switsh = 'left'").is_err());
    }

    #[test]
    fn absurd_sizes_are_brought_back() {
        let look: Look = toml::from_str("height = 9000\nwidth = 0\ncolumns = 200").unwrap();
        let look = look.checked();
        assert_eq!((look.height, look.width, look.columns), (60, 80, 6));
        assert!(GIVEN.iter().all(|(_, look)| look.checked() == *look));
    }
}
