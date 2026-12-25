//! Keys, and how a macro keeps them as text in a register.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    /// Ctrl and a lower-case letter or a sign.
    Ctrl(char),
    Esc,
    Enter,
    Tab,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
}

/// Keys without a character of their own, with their name in Vim's notation
/// and what stands for them in a register.
const NAMED: [(Key, &str, char); 11] = [
    (Key::Esc, "esc", '\u{1b}'),
    (Key::Enter, "cr", '\r'),
    (Key::Tab, "tab", '\t'),
    (Key::Backspace, "bs", '\u{8}'),
    (Key::Delete, "del", '\u{7f}'),
    (Key::Left, "left", '\u{e000}'),
    (Key::Right, "right", '\u{e001}'),
    (Key::Up, "up", '\u{e002}'),
    (Key::Down, "down", '\u{e003}'),
    (Key::Home, "home", '\u{e004}'),
    (Key::End, "end", '\u{e005}'),
];

/// Characters that have a name too, as they can't be seen or mean something.
const SIGNS: [(char, &str); 4] = [(' ', "space"), ('<', "lt"), ('|', "bar"), ('\\', "bslash")];

impl Key {
    /// Reads keys written like `dw`, `<Esc>`, `<C-r>` and `<lt>`. `<Nop>` is
    /// none.
    pub fn parse(keys: &str) -> Vec<Self> {
        if keys.eq_ignore_ascii_case("<nop>") {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut rest = keys;
        while let Some(c) = rest.chars().next() {
            let named = rest
                .strip_prefix('<')
                .and_then(|r| r.split_once('>'))
                .and_then(|(name, after)| Some((Self::named(name)?, after)));
            if let Some((key, after)) = named {
                out.push(key);
                rest = after;
            } else {
                out.push(Self::Char(c));
                rest = &rest[c.len_utf8()..];
            }
        }
        out
    }

    fn named(name: &str) -> Option<Self> {
        let name = name.to_lowercase();
        if let Some(c) = name.strip_prefix("c-") {
            return match c {
                "space" => None,
                c => c.chars().next().map(Self::Ctrl),
            };
        }
        let sign = SIGNS.iter().find(|sign| sign.1 == name);
        if let Some((sign, _)) = sign {
            return Some(Self::Char(*sign));
        }
        let name = match name.as_str() {
            "return" | "enter" => "cr",
            name => name,
        };
        NAMED.iter().find(|n| n.1 == name).map(|n| n.0)
    }

    /// How it's shown while a command isn't finished.
    pub(crate) fn shown(self) -> String {
        match self {
            Self::Char(' ') => "␣".into(),
            Self::Ctrl(c) => format!("^{}", c.to_uppercase()),
            key => key.as_text().into(),
        }
    }

    pub(crate) fn as_text(self) -> char {
        match self {
            Self::Char(c) => c,
            Self::Ctrl(c) => char::from(c as u8 & 0x1f),
            key => NAMED.iter().find(|n| n.0 == key).map_or('\0', |n| n.2),
        }
    }

    pub(crate) fn from_text(c: char) -> Self {
        if let Some(named) = NAMED.iter().find(|n| n.2 == c) {
            return named.0;
        }
        match c {
            '\n' => Self::Enter,
            c if c < ' ' => Self::Ctrl(char::from(c as u8 | 0x60)),
            c => Self::Char(c),
        }
    }
}
