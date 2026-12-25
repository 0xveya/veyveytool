//! Key combinations, however a tool spells them.
use std::fmt;

/// A key with the modifiers held, by the names veyveytool gives keys.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Key {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub name: String,
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let held = [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
            (self.win, "Super"),
        ];
        for (_, name) in held.iter().filter(|(held, _)| *held) {
            write!(f, "{name}+")?;
        }
        f.write_str(&self.name)
    }
}

/// veyveytool's name of a key and what others call it, in lower case without
/// spaces: .NET (Windows Forms, WPF and H.Hooks), Dear ImGui and Java.
const NAMES: &[(&str, &[&str])] = &[
    ("Space", &["space", "spacebar"]),
    ("Insert", &["insert", "ins"]),
    ("Delete", &["delete", "del"]),
    ("Home", &["home"]),
    ("End", &["end"]),
    ("PageUp", &["pageup", "prior", "pgup"]),
    ("PageDown", &["pagedown", "next", "pgdown", "pgdn"]),
    ("Up", &["up", "uparrow"]),
    ("Down", &["down", "downarrow"]),
    ("Left", &["left", "leftarrow"]),
    ("Right", &["right", "rightarrow"]),
    ("Pause", &["pause"]),
    ("ScrollLock", &["scrolllock", "scroll"]),
    ("NumAdd", &["add", "kpadd", "numpad+"]),
    ("NumSubtract", &["subtract", "kpsubtract", "numpad-"]),
    ("NumMultiply", &["multiply", "kpmultiply", "numpad*"]),
    ("NumDivide", &["divide", "kpdivide", "numpad/"]),
    (
        "NumDecimal",
        &["decimal", "kpdecimal", "numpad.", "numpad,"],
    ),
    ("Minus", &["oemminus", "-", "minus"]),
    ("Equal", &["oemplus", "=", "equals"]),
    (
        "BracketLeft",
        &["oem4", "oemopenbrackets", "[", "openbracket"],
    ),
    (
        "BracketRight",
        &["oem6", "oemclosebrackets", "]", "closebracket"],
    ),
    ("Semicolon", &["oem1", "oemsemicolon", ";", "semicolon"]),
    ("Quote", &["oem7", "oemquotes", "'", "quote"]),
    ("Comma", &["oemcomma", ",", "comma"]),
    ("Period", &["oemperiod", ".", "period"]),
    ("Slash", &["oem2", "oemquestion", "/", "slash"]),
    ("Backslash", &["oem5", "oempipe", "\\", "backslash"]),
    ("Grave", &["oem3", "oemtilde", "`", "backquote"]),
];

/// veyveytool's name of a key, `None` for one it has no hotkeys on.
fn known(name: &str) -> Option<String> {
    let name: String = name.chars().filter(|c| !c.is_whitespace()).collect();
    let name = name.to_ascii_lowercase();
    if let Some((known, _)) = NAMES.iter().find(|(_, names)| names.contains(&&*name)) {
        return Some((*known).into());
    }
    let digit = |text: &str| matches!(text.as_bytes(), [b'0'..=b'9']);
    match name.as_bytes() {
        [b'a'..=b'z' | b'0'..=b'9'] => return Some(name.to_ascii_uppercase()),
        // The digits' names in .NET.
        [b'd', b'0'..=b'9'] => return Some(name[1..].into()),
        _ => {}
    }
    for prefix in ["numpad-", "numpad", "kp"] {
        if let Some(rest) = name.strip_prefix(prefix).filter(|rest| digit(rest)) {
            return Some(format!("Num{rest}"));
        }
    }
    let number: u8 = name.strip_prefix('f')?.parse().ok()?;
    (1..=24).contains(&number).then(|| format!("F{number}"))
}

impl Key {
    /// The key these names mean together, in any order.
    pub fn from_names<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        let mut key = Self::default();
        for name in names {
            match name.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "lctrl" | "rctrl" => key.ctrl = true,
                "alt" | "lalt" | "ralt" => key.alt = true,
                "shift" | "lshift" | "rshift" => key.shift = true,
                "win" | "super" | "meta" | "windows" | "lwin" | "rwin" | "lsuper" | "rsuper" => {
                    key.win = true;
                }
                // Two keys at once aren't a hotkey here.
                name if key.name.is_empty() => key.name = known(name)?,
                _ => return None,
            }
        }
        (!key.name.is_empty()).then_some(key)
    }

    /// Names joined by `+`, like `LCtrl+F5`; also `Ctrl + NumPad +`.
    pub fn parse(text: &str) -> Option<Self> {
        if text.contains(" + ") {
            return Self::from_names(text.split(" + "));
        }
        Self::from_names(text.split('+'))
    }

    /// Windows' number of a key, which some tools store alone.
    pub fn from_virtual(code: u32) -> Option<Self> {
        let name = match code {
            0x13 => "Pause",
            0x20 => "Space",
            0x21 => "PageUp",
            0x22 => "PageDown",
            0x23 => "End",
            0x24 => "Home",
            0x25 => "Left",
            0x26 => "Up",
            0x27 => "Right",
            0x28 => "Down",
            0x2d => "Insert",
            0x2e => "Delete",
            0x6a => "NumMultiply",
            0x6b => "NumAdd",
            0x6d => "NumSubtract",
            0x6e => "NumDecimal",
            0x6f => "NumDivide",
            0x91 => "ScrollLock",
            0xba => "Semicolon",
            0xbb => "Equal",
            0xbc => "Comma",
            0xbd => "Minus",
            0xbe => "Period",
            0xbf => "Slash",
            0xc0 => "Grave",
            0xdb => "BracketLeft",
            0xdc => "Backslash",
            0xdd => "BracketRight",
            0xde => "Quote",
            _ => "",
        };
        let name = match code {
            0x30..=0x39 | 0x41..=0x5a => char::from_u32(code)?.to_string(),
            0x60..=0x69 => format!("Num{}", code - 0x60),
            0x70..=0x87 => format!("F{}", code - 0x6f),
            _ if name.is_empty() => return None,
            _ => name.into(),
        };
        Some(Self {
            name,
            ..Self::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Key;

    fn parsed(text: &str) -> Option<String> {
        Key::parse(text).map(|key| key.to_string())
    }

    #[test]
    fn every_tools_spelling_is_understood() {
        for (text, key) in [
            // H.Hooks: by key code, so the modifiers of one side come last.
            ("F5+LCtrl", "Ctrl+F5"),
            ("D1+LShift+RAlt", "Alt+Shift+1"),
            ("NumPad7", "Num7"),
            ("Prior+Ctrl", "Ctrl+PageUp"),
            ("Add", "NumAdd"),
            ("OemTilde", "Grave"),
            ("Oem4+LWin", "Super+BracketLeft"),
            // Dear ImGui.
            ("rshift+h", "Shift+H"),
            ("ctrl+kpadd", "Ctrl+NumAdd"),
            ("pgdown", "PageDown"),
            ("[", "BracketLeft"),
            ("0", "0"),
            // Java.
            ("Ctrl + Shift + F5", "Ctrl+Shift+F5"),
            ("NumPad 1", "Num1"),
            ("Ctrl + NumPad +", "Ctrl+NumAdd"),
            ("Page Up", "PageUp"),
            ("Back Quote", "Grave"),
        ] {
            assert_eq!(parsed(text).as_deref(), Some(key), "{text}");
        }
    }

    #[test]
    fn what_no_hotkey_can_be_is_refused() {
        for text in [
            "",
            "None",
            "LCtrl",
            "Tab",
            "Return",
            "A+B",
            "XButton1",
            "f25",
            "gamepadl1",
            "é",
        ] {
            assert_eq!(parsed(text), None, "{text}");
        }
    }

    #[test]
    fn numbers_of_keys_are_named() {
        let name = |code| Key::from_virtual(code).map(|key| key.to_string());
        assert_eq!(name(0x74).as_deref(), Some("F5"));
        assert_eq!(name(0x41).as_deref(), Some("A"));
        assert_eq!(name(0x65).as_deref(), Some("Num5"));
        assert_eq!(name(219).as_deref(), Some("BracketLeft"));
        // Escape stands for no key.
        assert_eq!(name(27), None);
        assert_eq!(name(0x01), None);
    }
}
