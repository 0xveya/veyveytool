//! The themes that are there from the start.
use crate::{Color, Role, Theme};
use std::collections::BTreeMap;

/// Its name, and its colors in the order of [`COLUMNS`]; 0 for one that comes
/// from the others.
type Given = (&'static str, [u32; COLUMNS.len()]);

const COLUMNS: [Role; 12] = [
    Role::Background,
    Role::Surface,
    Role::Popup,
    Role::Border,
    Role::Text,
    Role::Muted,
    Role::Accent,
    Role::Good,
    Role::Warning,
    Role::Bad,
    Role::Info,
    Role::Attack,
];

/// Of the ones that aren't ours, the colors are from their own palettes.
#[rustfmt::skip]
const GIVEN: [Given; 13] = [
    ("Rose",  [0x09090b, 0x111114, 0x24222a, 0x2c2c33, 0xf4f1f5, 0xb7b3c0, 0xf69ac0, 0x5cc98a, 0xf0c27a, 0xf85149, 0x6cb6ff, 0xff963c]),
    ("Amber", [0x09090b, 0x111114, 0x24222a, 0x2c2c33, 0xf4f1f5, 0xb7b3c0, 0xf6c785, 0x5cc98a, 0xf0c27a, 0xf85149, 0x6cb6ff, 0xff963c]),
    ("Ice",   [0x09090b, 0x111114, 0x24222a, 0x2c2c33, 0xf4f1f5, 0xb7b3c0, 0x9ccef8, 0x5cc98a, 0xf0c27a, 0xf85149, 0x6cb6ff, 0xff963c]),
    ("Erdtree", [0x0f0d08, 0x18150e, 0x2b2619, 0x393223, 0xf3ead3, 0xc0b494, 0xe3b95b, 0x9cb86a, 0xe8a15a, 0xe0685a, 0x86b3c4, 0]),
    ("Paper", [0xfaf8f5, 0xf1eee9, 0xffffff, 0xd9d4cc, 0x24211e, 0x635d55, 0xb8336a, 0x1f7a48, 0x8f5b00, 0xc22f2a, 0x1f66ad, 0]),
    ("Catppuccin Mocha", [0x1e1e2e, 0x181825, 0x313244, 0x45475a, 0xcdd6f4, 0xa6adc8, 0xcba6f7, 0xa6e3a1, 0xf9e2af, 0xf38ba8, 0x89b4fa, 0xfab387]),
    ("Catppuccin Latte", [0xeff1f5, 0xe6e9ef, 0xffffff, 0xccd0da, 0x4c4f69, 0, 0x8839ef, 0, 0, 0xd20f39, 0x1e66f5, 0]),
    ("Gruvbox", [0x1d2021, 0x282828, 0x3c3836, 0x504945, 0xebdbb2, 0xbdae93, 0xfabd2f, 0xb8bb26, 0xfe8019, 0xfb4934, 0x83a598, 0xd65d0e]),
    ("Nord", [0x2e3440, 0x2b303b, 0x3b4252, 0x4c566a, 0xeceff4, 0xd8dee9, 0x88c0d0, 0xa3be8c, 0xebcb8b, 0, 0x81a1c1, 0xd08770]),
    ("Tokyo Night", [0x1a1b26, 0x16161e, 0x292e42, 0x3b4261, 0xc0caf5, 0xa9b1d6, 0xbb9af7, 0x9ece6a, 0xe0af68, 0xf7768e, 0x7aa2f7, 0xff9e64]),
    ("Rosé Pine", [0x191724, 0x1f1d2e, 0x26233a, 0x403d52, 0xe0def4, 0, 0xebbcba, 0x9ccfd8, 0xf6c177, 0xeb6f92, 0xc4a7e7, 0]),
    ("Dracula", [0x282a36, 0x21222c, 0x343746, 0x44475a, 0xf8f8f2, 0, 0xff79c6, 0x50fa7b, 0xf1fa8c, 0xff5555, 0x8be9fd, 0xffb86c]),
    ("High contrast", [0x000000, 0x141414, 0x242424, 0x8a8a8a, 0xffffff, 0xe0e0e0, 0xffd400, 0x4be38a, 0xffb000, 0xff7070, 0x70c0ff, 0]),
];

/// The colors of the given theme with this name, if there is one.
pub(crate) fn colors(name: &str) -> BTreeMap<Role, Color> {
    let given = GIVEN
        .iter()
        .find(|(given, _)| given.eq_ignore_ascii_case(name));
    given.map_or_else(BTreeMap::new, |(_, colors)| {
        (COLUMNS.into_iter().zip(colors))
            .filter(|(role, color)| **color != 0 || *role == Role::Background)
            .map(|(role, color)| (role, Color(*color)))
            .collect()
    })
}

/// The themes that are there from the start, the first one for whoever hasn't
/// chosen.
pub fn given() -> Vec<Theme> {
    let themes = GIVEN.iter().map(|(name, _)| Theme {
        name: (*name).to_owned(),
        base: None,
        colors: colors(name),
    });
    themes.collect()
}
