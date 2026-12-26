//! Keys that stand for other ones, like `:map` in Vim.
use crate::{
    Ask, Mode, Vim,
    key::Key,
    parse::{self, Motion, Over, Token, What},
    register::Clipboard,
    text::prev,
};

const LEADER: &str = "<leader>";
/// Mappings that go on forever end here.
const DEEPEST: usize = 100;

/// Where a mapping works.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MapMode {
    Normal,
    Visual,
    /// Also while replacing.
    Insert,
    /// After an operator, like the `w` in `dw`.
    Operator,
}

impl From<Mode> for MapMode {
    fn from(mode: Mode) -> Self {
        match mode {
            Mode::Normal => Self::Normal,
            Mode::Insert | Mode::Replace => Self::Insert,
            Mode::Visual | Mode::VisualLine | Mode::VisualBlock => Self::Visual,
        }
    }
}

/// What a mapping does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Does {
    Keys {
        keys: Vec<Key>,
        /// They may be mapped themselves.
        is_remap: bool,
    },
    /// The host has a function with this number.
    Call(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mapping {
    pub mode: MapMode,
    pub from: Vec<Key>,
    pub does: Does,
}

#[derive(Clone, Debug)]
pub struct Keymap {
    /// What `<leader>` stands for in keys read after it was set.
    pub leader: Vec<Key>,
    mappings: Vec<Mapping>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self {
            leader: vec![Key::Char('\\')],
            mappings: Vec::new(),
        }
    }
}

impl Keymap {
    /// Reads keys like [`Key::parse`], with `<leader>`.
    pub fn keys(&self, text: &str) -> Vec<Key> {
        let mut keys = Vec::new();
        let mut rest = text;
        while !rest.is_empty() {
            let found = rest.char_indices().find_map(|(at, _)| {
                let name = rest.get(at..at + LEADER.len())?;
                name.eq_ignore_ascii_case(LEADER).then_some(at)
            });
            let at = found.unwrap_or(rest.len());
            keys.extend(Key::parse(&rest[..at]));
            if found.is_none() {
                break;
            }
            keys.extend(&self.leader);
            rest = &rest[at + LEADER.len()..];
        }
        keys
    }

    /// Maps keys, in place of what they were mapped to before.
    pub fn set(&mut self, mapping: Mapping) {
        self.remove(mapping.mode, &mapping.from);
        if !mapping.from.is_empty() {
            self.mappings.push(mapping);
        }
    }

    /// Whether there was one.
    pub fn remove(&mut self, mode: MapMode, from: &[Key]) -> bool {
        let before = self.mappings.len();
        self.mappings
            .retain(|mapping| mapping.mode != mode || mapping.from != from);
        self.mappings.len() < before
    }

    pub fn mappings(&self) -> &[Mapping] {
        &self.mappings
    }

    /// Whether a mapping starts with this key or has it somewhere.
    pub fn uses(&self, key: Key) -> bool {
        (self.mappings.iter()).any(|mapping| mapping.from.contains(&key))
    }

    /// Whether `typed` may still become a longer mapping.
    pub(crate) fn may_go_on(&self, mode: MapMode, typed: &[Key]) -> bool {
        let longer = |mapping: &Mapping| {
            mapping.mode == mode
                && mapping.from.len() > typed.len()
                && mapping.from.starts_with(typed)
        };
        self.mappings.iter().any(longer)
    }

    /// The longest mapping `typed` starts with.
    fn longest(&self, mode: MapMode, typed: &[Key]) -> Option<&Mapping> {
        let mapped = self.mappings.iter();
        mapped
            .filter(|mapping| mapping.mode == mode && typed.starts_with(&mapping.from))
            .max_by_key(|mapping| mapping.from.len())
    }
}

impl Vim {
    /// Which mappings work now. None do for the name of a register, what `f`
    /// looks for and the like.
    fn map_mode(&self, key: Key) -> Option<MapMode> {
        if self.line.is_some() {
            return None;
        }
        let mode = MapMode::from(self.mode);
        let Some(last) = self.pending.last() else {
            return Some(mode);
        };
        let is_digit = |key| matches!(key, Key::Char(c) if c.is_ascii_digit());
        if mode == MapMode::Insert
            || key == Key::Char('0') && matches!(last, Token::Key(last) if is_digit(*last))
        {
            return None;
        }
        // Where the end of the line could be meant, any motion can.
        let mut probe = self.pending.clone();
        probe.push(Token::Key(Key::Char('$')));
        match parse::command(&probe, self.context()).ok()?.what {
            What::Move(Motion::LineEnd) => Some(mode),
            What::Operate {
                over: Over::Motion(Motion::LineEnd),
                ..
            } => Some(MapMode::Operator),
            _ => None,
        }
    }

    /// A key that was typed, which may be a part of a mapping. False if it's
    /// for the editor.
    pub(crate) fn typed_key(&mut self, key: Key, clipboard: &mut dyn Clipboard) -> bool {
        let is_insert = MapMode::from(self.mode) == MapMode::Insert;
        if is_insert && !self.text[..self.cursor].ends_with(&self.waiting_text()) {
            self.waiting.clear();
        }
        if !is_insert && key == Key::Esc && !self.waiting.is_empty() {
            self.waiting.clear();
            self.pending.clear();
            return true;
        }
        let written = if is_insert { self.waiting.len() } else { 0 };
        self.waiting.push(key);
        self.settle(written, false, clipboard)
    }

    /// What the waiting keys have written so far, in insert mode.
    fn waiting_text(&self) -> String {
        let keys = self.waiting.iter();
        let chars = keys.filter_map(|key| match key {
            Key::Char(c) => Some(*c),
            _ => None,
        });
        chars.collect()
    }

    /// Runs the waiting keys as far as it's clear what they are. The first
    /// `written` ones are in the text already: insert mode shows letters
    /// before it knows. False if the last key is for the editor.
    pub(crate) fn settle(
        &mut self,
        mut written: usize,
        is_over: bool,
        clipboard: &mut dyn Clipboard,
    ) -> bool {
        let mut has_done = is_over;
        while let Some(first) = self.waiting.first().copied() {
            let mode = self.map_mode(first);
            if let Some(mode) = mode
                && !is_over
                && self.keymap.may_go_on(mode, &self.waiting)
            {
                if mode != MapMode::Insert {
                    return true;
                }
                let Some(Key::Char(_)) = self.waiting.last() else {
                    return true;
                };
                let is_replace = self.mode == Mode::Replace;
                if !has_done && !is_replace && written + 1 == self.waiting.len() {
                    return false;
                }
                for at in written..self.waiting.len() {
                    let key = self.waiting[at];
                    if matches!(key, Key::Char(_)) {
                        self.press_here(key, clipboard);
                    }
                }
                return true;
            }
            let mapping = mode.and_then(|mode| self.keymap.longest(mode, &self.waiting));
            if let Some(mapping) = mapping.cloned() {
                self.rub_out_letters(written);
                written = 0;
                self.waiting.drain(..mapping.from.len());
                let rest = std::mem::take(&mut self.waiting);
                self.run_mapping(&mapping, clipboard);
                if !self.has_failed {
                    self.waiting = rest;
                }
                has_done = true;
                continue;
            }
            self.waiting.remove(0);
            let is_written = written > 0 && matches!(first, Key::Char(_));
            written = written.saturating_sub(1);
            if is_written {
                continue;
            }
            if has_done || !self.waiting.is_empty() {
                self.press_here(first, clipboard);
            } else if self.press(first, clipboard).is_none() {
                return false;
            }
            has_done = true;
        }
        true
    }

    /// Takes the letters of the first waiting keys out of the text again.
    fn rub_out_letters(&mut self, written: usize) {
        let keys = self.waiting[..written].iter();
        let letters = keys.filter(|key| matches!(key, Key::Char(_))).count();
        for _ in 0..letters {
            if self.mode == Mode::Replace {
                self.replace_key(Key::Backspace);
            } else {
                self.take_away(prev(&self.text, self.cursor));
            }
        }
    }

    /// Presses a key whose letter isn't typed by the editor.
    fn press_here(&mut self, key: Key, clipboard: &mut dyn Clipboard) {
        let was = std::mem::replace(&mut self.types_itself, true);
        self.press(key, clipboard);
        self.types_itself = was;
    }

    fn run_mapping(&mut self, mapping: &Mapping, clipboard: &mut dyn Clipboard) {
        self.has_failed = false;
        match &mapping.does {
            Does::Call(function) => self.asks.push(Ask::Call(*function)),
            Does::Keys { keys, is_remap } => {
                self.as_one_step(|vim| {
                    let mut keys = keys.as_slice();
                    // Else `nmap j jzz` would never end.
                    if *is_remap && let Some(rest) = keys.strip_prefix(mapping.from.as_slice()) {
                        vim.press_all(&mapping.from, false, clipboard);
                        keys = rest;
                    }
                    if !vim.has_failed {
                        vim.press_all(keys, *is_remap, clipboard);
                    }
                });
            }
        }
    }

    /// Presses keys as if they were typed, up to the first that can't be done.
    pub fn press_all(&mut self, keys: &[Key], is_remap: bool, clipboard: &mut dyn Clipboard) {
        if self.mapped >= DEEPEST {
            self.message = Some("The mapping never ends".into());
            return self.fail();
        }
        self.has_failed = false;
        self.mapped += 1;
        if is_remap {
            let rest = std::mem::replace(&mut self.waiting, keys.to_vec());
            self.settle(0, true, clipboard);
            self.waiting = rest;
        } else {
            for key in keys {
                self.press_here(*key, clipboard);
                if self.has_failed {
                    break;
                }
            }
        }
        self.mapped -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keymap(maps: &[(&str, &str)]) -> Keymap {
        let mut keymap = Keymap::default();
        for (from, to) in maps {
            keymap.set(Mapping {
                mode: MapMode::Normal,
                from: Key::parse(from),
                does: keys(to),
            });
        }
        keymap
    }

    fn keys(keys: &str) -> Does {
        Does::Keys {
            keys: Key::parse(keys),
            is_remap: false,
        }
    }

    #[test]
    fn the_longest_mapping_wins() {
        let map = keymap(&[("g", "1"), ("gab", "2")]);
        let normal = |typed| map.longest(MapMode::Normal, &Key::parse(typed));
        assert_eq!(normal("ga").map(|m| &m.does), Some(&keys("1")));
        assert_eq!(normal("gabc").map(|m| &m.does), Some(&keys("2")));
        assert_eq!(normal("a"), None);
        assert!(map.may_go_on(MapMode::Normal, &Key::parse("ga")));
        assert!(!map.may_go_on(MapMode::Normal, &Key::parse("gab")));
        assert!(!map.may_go_on(MapMode::Insert, &Key::parse("g")));
    }

    #[test]
    fn reads_the_leader() {
        let mut map = Keymap::default();
        assert_eq!(map.keys("<Leader>f"), Key::parse("\\f"));
        map.leader = Key::parse("<Space>");
        assert_eq!(map.keys("g<leader>ü<leader>"), Key::parse("g ü "));
        assert_eq!(map.keys("<lead"), Key::parse("<lead"));
    }

    #[test]
    fn a_new_mapping_takes_the_place_of_the_old() {
        let mut map = keymap(&[("g", "1"), ("g", "2")]);
        assert_eq!(map.mappings().len(), 1);
        assert!(map.remove(MapMode::Normal, &Key::parse("g")));
        assert!(!map.remove(MapMode::Normal, &Key::parse("g")));
    }
}
