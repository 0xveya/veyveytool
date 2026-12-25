//! Registers: what was yanked and deleted.
use std::collections::HashMap;

/// The computer's clipboard, for the registers `+` and `*`.
pub trait Clipboard {
    fn get(&mut self) -> Option<String>;
    fn set(&mut self, text: &str);
}

/// Without one, `+` and `*` are registers like any other.
impl Clipboard for () {
    fn get(&mut self) -> Option<String> {
        None
    }

    fn set(&mut self, _: &str) {}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Chars,
    /// The text ends with a newline.
    Lines,
    /// A rectangle this wide, a line of the text per line.
    Block(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Register {
    pub text: String,
    pub shape: Shape,
}

#[derive(Default)]
pub struct Registers {
    by_name: HashMap<char, Register>,
    /// The register that was written last, which the unnamed one shows.
    last: Option<Register>,
    /// Yanks and deletes without a register go to the clipboard too.
    pub uses_clipboard: bool,
}

impl Registers {
    pub fn get(&self, name: Option<char>, clipboard: &mut dyn Clipboard) -> Option<Register> {
        let name = name.unwrap_or('"');
        let is_unnamed = name == '"';
        if matches!(name, '+' | '*') || (is_unnamed && self.uses_clipboard) {
            let ours = if is_unnamed {
                self.last.as_ref()
            } else {
                self.by_name.get(&'+')
            };
            let Some(text) = clipboard.get() else {
                return ours.cloned();
            };
            // It may still be ours, then its shape is known.
            if let Some(ours) = ours.filter(|r| r.text == text) {
                return Some(ours.clone());
            }
            let shape = if text.ends_with('\n') {
                Shape::Lines
            } else {
                Shape::Chars
            };
            return Some(Register { text, shape });
        }
        if is_unnamed {
            return self.last.clone();
        }
        self.by_name.get(&name.to_ascii_lowercase()).cloned()
    }

    pub fn put(&mut self, name: char, text: String) {
        let shape = Shape::Chars;
        self.by_name.insert(name, Register { text, shape });
    }

    pub fn yank(&mut self, name: Option<char>, new: Register, clipboard: &mut dyn Clipboard) {
        if !self.named(name, &new, clipboard) {
            self.by_name.insert('0', new.clone());
            self.unnamed(new, clipboard);
        }
    }

    /// `is_big`: a text over lines, or one from a motion that goes far.
    pub fn delete(
        &mut self,
        name: Option<char>,
        new: Register,
        is_big: bool,
        clipboard: &mut dyn Clipboard,
    ) {
        if self.named(name, &new, clipboard) {
            return;
        }
        if is_big {
            for n in (b'1'..b'9').rev() {
                if let Some(older) = self.by_name.remove(&char::from(n)) {
                    self.by_name.insert(char::from(n + 1), older);
                }
            }
            self.by_name.insert('1', new.clone());
        } else {
            self.by_name.insert('-', new.clone());
        }
        self.unnamed(new, clipboard);
    }

    fn unnamed(&mut self, new: Register, clipboard: &mut dyn Clipboard) {
        if self.uses_clipboard {
            clipboard.set(&new.text);
        }
        self.last = Some(new);
    }

    /// Whether it went into a register with a name (or into nothing, `_`).
    fn named(&mut self, name: Option<char>, new: &Register, clipboard: &mut dyn Clipboard) -> bool {
        let Some(name) = name.filter(|n| *n != '"') else {
            return false;
        };
        if name == '_' {
            return true;
        }
        let mut new = new.clone();
        if matches!(name, '+' | '*') {
            clipboard.set(&new.text);
            self.by_name.insert('+', new.clone());
        } else {
            let key = name.to_ascii_lowercase();
            if name.is_ascii_uppercase()
                && let Some(old) = self.by_name.remove(&key)
            {
                new = joined(old, new);
            }
            self.by_name.insert(key, new.clone());
        }
        self.last = Some(new);
        true
    }
}

/// What `"A` adds. With whole lines on either side it's all whole lines.
fn joined(mut old: Register, new: Register) -> Register {
    let is_lines = old.shape == Shape::Lines || new.shape == Shape::Lines;
    if is_lines && !old.text.ends_with('\n') {
        old.text.push('\n');
    }
    old.text.push_str(&new.text);
    if is_lines {
        if !old.text.ends_with('\n') {
            old.text.push('\n');
        }
        old.shape = Shape::Lines;
    }
    old
}
