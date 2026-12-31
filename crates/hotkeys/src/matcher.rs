//! Platform-independent Windows virtual-key table and low-level hook state
//! machine. Compiled on every platform so the matching, stuck-modifier
//! recovery, repeat suppression, and key-name round-trip logic are unit-tested
//! on Linux CI as well as Windows.

pub const CTRL: u8 = 1;
pub const ALT: u8 = 2;
pub const SHIFT: u8 = 4;
pub const WIN: u8 = 8;

pub const VK_BACK: u32 = 0x08;
pub const VK_ESCAPE: u32 = 0x1B;
pub const VK_DELETE: u32 = 0x2E;
pub const VK_F4: u32 = 0x73;

pub const VK_SHIFT: u32 = 0x10;
pub const VK_CONTROL: u32 = 0x11;
pub const VK_MENU: u32 = 0x12;
pub const VK_LWIN: u32 = 0x5B;
pub const VK_RWIN: u32 = 0x5C;
pub const VK_LSHIFT: u32 = 0xA0;
pub const VK_RSHIFT: u32 = 0xA1;
pub const VK_LCONTROL: u32 = 0xA2;
pub const VK_RCONTROL: u32 = 0xA3;
pub const VK_LMENU: u32 = 0xA4;
pub const VK_RMENU: u32 = 0xA5;

/// Track both left/right and generic virtual-key codes: hardware keyboards
/// emit L/R VKs while some synthetic tools and RDP layers emit generic ones.
pub const MODIFIERS: [(u32, u8); 11] = [
    (VK_LCONTROL, CTRL),
    (VK_RCONTROL, CTRL),
    (VK_CONTROL, CTRL),
    (VK_LMENU, ALT),
    (VK_RMENU, ALT),
    (VK_MENU, ALT),
    (VK_LSHIFT, SHIFT),
    (VK_RSHIFT, SHIFT),
    (VK_SHIFT, SHIFT),
    (VK_LWIN, WIN),
    (VK_RWIN, WIN),
];

/// Keys that can be a hotkey alone, see [`crate::ALONE`].
pub fn is_alone(vk: u32) -> bool {
    matches!(vk, VK_RSHIFT | VK_RCONTROL)
}

/// The key that was pressed, not what Num Lock or Shift make of it: a number on
/// the keypad is an arrow or Home, End, Insert… without Num Lock or with Shift.
/// Its scan code is another one than that of the arrows, which are `extended`.
pub fn pressed_key(vk: u32, scan: u32, extended: bool) -> u32 {
    if extended {
        return vk;
    }
    match (vk, scan) {
        (0x2D, 0x52) => 0x60,
        (0x23, 0x4F) => 0x61,
        (0x28, 0x50) => 0x62,
        (0x22, 0x51) => 0x63,
        (0x25, 0x4B) => 0x64,
        (0x0C, 0x4C) => 0x65,
        (0x27, 0x4D) => 0x66,
        (0x24, 0x47) => 0x67,
        (0x26, 0x48) => 0x68,
        (0x21, 0x49) => 0x69,
        (0x2E, 0x53) => 0x6E,
        _ => vk,
    }
}

/// Whether Windows only acts as if Shift was let go, or pressed again. It does
/// so around a key of the keypad that's pressed with Shift and Num Lock.
pub fn is_pretended(vk: u32, scan: u32) -> bool {
    matches!(vk, VK_SHIFT | VK_LSHIFT | VK_RSHIFT) && scan & 0x200 != 0
}

/// Grace window during which a freshly observed modifier transition is trusted
/// over `GetAsyncKeyState`, which can lag by a couple of milliseconds during
/// fast `SendInput` bursts.
const MODIFIER_GRACE_MS: u32 = 100;

/// How long Shift counts as held without another sign of it. As long as a key
/// of the keypad is, it repeats sooner.
const SHIFT_HIDDEN_MS: u32 = 1500;

/// Maximum interval between auto-repeats of a held swallowed trigger key
/// before assuming its key-up was lost (e.g. UAC or an elevated window).
const HELD_REPEAT_TIMEOUT_MS: u32 = 1500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub vk: u32,
    pub mods: u8,
    pub index: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Forward unmodified to the next hook.
    PassThrough,
    /// Swallow the key (repeat or key-up of a matched or recorded key).
    Swallow,
    /// A configured hotkey fired; swallow the key and optionally suppress
    /// Alt/Win menu activation on the foreground window.
    Fired { index: usize, suppress_menu: bool },
    /// A configured hotkey fired, and the game gets the key as well.
    Shared { index: usize },
    /// A key combination was captured for the shortcut editor; swallow it.
    Recorded { combo: String, suppress_menu: bool },
}

struct Held {
    vk: u32,
    time: u32,
    swallow: bool,
}

impl Held {
    fn outcome(&self) -> Outcome {
        if self.swallow {
            Outcome::Swallow
        } else {
            Outcome::PassThrough
        }
    }
}

pub struct Matcher {
    pub entries: Vec<Entry>,
    /// A trigger keeps its first decision until release, even if modifiers change.
    held: Vec<Held>,
    /// `(is_down, last_change_time_ms)` for each entry in [`MODIFIERS`].
    modifiers: [(bool, u32); MODIFIERS.len()],
    /// Since when Shift is held though Windows says it isn't. See
    /// [`is_pretended`].
    shift_hidden: Option<u32>,
    /// Suppress matching while the app is recording a shortcut.
    pub recording: bool,
    /// Also capture raw combinations directly when the app is foreground.
    pub capture_raw: bool,
    /// Leave the keys of hotkeys to the game too.
    pub share: bool,
    /// Whether hotkeys run where the focus is now.
    pub allowed: bool,
    /// Whether that's the attached game, which keys pressed alone need.
    pub in_game: bool,
    /// The last key that went down is one of those, while recording.
    alone: Option<u32>,
}

impl Default for Matcher {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            held: Vec::new(),
            modifiers: [(false, 0); MODIFIERS.len()],
            shift_hidden: None,
            recording: false,
            capture_raw: false,
            share: false,
            allowed: true,
            in_game: false,
            alone: None,
        }
    }
}

impl Matcher {
    pub fn seed_modifiers(&mut self, initial: [bool; MODIFIERS.len()], now_ms: u32) {
        for (slot, down) in self.modifiers.iter_mut().zip(initial) {
            *slot = (down, now_ms);
        }
    }

    /// Whether a hotkey is on this key, with any modifiers.
    pub fn has(&self, vk: u32) -> bool {
        self.entries.iter().any(|entry| entry.vk == vk)
    }

    pub fn clear_held(&mut self) {
        self.held.clear();
    }

    /// Windows pretends to let go of Shift, or to press it again.
    pub fn hide_shift(&mut self, is_hidden: bool, time_ms: u32) {
        self.shift_hidden = is_hidden.then_some(time_ms);
    }

    /// A key is pressed. Shift is only hidden while Windows takes the keypad's
    /// numbers for arrows and the like. Otherwise the event that ends it got
    /// lost, as an elevated window had the focus or the screen was locked.
    pub fn check_hidden_shift(&mut self, vk: u32, scan: u32, extended: bool, time_ms: u32) {
        if MODIFIERS.iter().any(|(modifier, _)| *modifier == vk) {
            return;
        }
        let is_shifted = pressed_key(vk, scan, extended) != vk;
        let is_hidden = |since: u32| time_ms.wrapping_sub(since) <= SHIFT_HIDDEN_MS;
        self.shift_hidden = (self.shift_hidden)
            .filter(|since| is_shifted && is_hidden(*since))
            .map(|_| time_ms);
    }

    /// Process one low-level keyboard event.
    /// `app_foreground` indicates whether our own process currently owns the
    /// foreground window (only queried when `capture_raw` is active).
    /// Without [`allowed`](Self::allowed), hotkeys are left alone.
    pub fn on_key(
        &mut self,
        vk: u32,
        is_down: bool,
        is_up: bool,
        time_ms: u32,
        app_foreground: bool,
        is_async_down: impl Fn(u32) -> bool,
    ) -> Outcome {
        if let Some(i) = MODIFIERS.iter().position(|&(m, _)| m == vk) {
            let (was_down, since) = self.modifiers[i];
            let is_repeat = was_down && time_ms.wrapping_sub(since) <= HELD_REPEAT_TIMEOUT_MS;
            if is_down || is_up {
                if MODIFIERS[i].1 == SHIFT {
                    self.shift_hidden = None;
                }
                // Windows reports Ctrl, Shift and Alt under both a side-specific
                // code and a generic alias. A cached alias must not outlive release.
                for (j, &(alias, bit)) in MODIFIERS.iter().enumerate() {
                    if bit == MODIFIERS[i].1 && matches!(alias, VK_CONTROL | VK_SHIFT | VK_MENU) {
                        self.modifiers[j] = (false, time_ms);
                    }
                }
                self.modifiers[i] = (is_down, time_ms);
            }
            return self.on_alone(vk, is_down && !is_repeat, is_up, app_foreground);
        }
        if is_down {
            self.alone = None;
        }
        if is_up {
            if let Some(i) = self.held.iter().position(|key| key.vk == vk) {
                return self.held.remove(i).outcome();
            }
            return Outcome::PassThrough;
        }
        if !is_down {
            return Outcome::PassThrough;
        }
        if let Some(i) = self.held.iter().position(|key| key.vk == vk) {
            if time_ms.wrapping_sub(self.held[i].time) <= HELD_REPEAT_TIMEOUT_MS {
                self.held[i].time = time_ms;
                return self.held[i].outcome();
            }
            // Key-up was lost (e.g. focus moved to an elevated window);
            // evict the stale entry and process this press normally.
            self.held.remove(i);
        }
        let mods = self.reconcile_modifiers(time_ms, is_async_down);
        if self.recording {
            if self.capture_raw
                && app_foreground
                && let Some(combo) = self.record_key(vk, mods, time_ms)
            {
                return Outcome::Recorded {
                    combo,
                    suppress_menu: (mods & (ALT | WIN)) != 0,
                };
            }
            return Outcome::PassThrough;
        }
        if let Some(entry) = self
            .entries
            .iter()
            .find(|e| self.allowed && e.vk == vk && e.mods == mods)
            .copied()
        {
            self.held.push(Held {
                vk,
                time: time_ms,
                swallow: !self.share,
            });
            if self.share {
                return Outcome::Shared { index: entry.index };
            }
            return Outcome::Fired {
                index: entry.index,
                suppress_menu: (mods & (ALT | WIN)) != 0,
            };
        }
        if self.has(vk) {
            self.held.push(Held {
                vk,
                time: time_ms,
                swallow: false,
            });
        }
        Outcome::PassThrough
    }

    /// A key for other keys goes down or up. It's never kept from the game.
    fn on_alone(&mut self, vk: u32, is_down: bool, is_up: bool, app_foreground: bool) -> Outcome {
        if self.recording {
            let is_it = is_alone(vk) && self.capture_raw && app_foreground;
            if is_down {
                self.alone = is_it.then_some(vk);
            } else if is_up
                && self.alone.take() == Some(vk)
                && let Some(combo) = name_from_vk(vk)
            {
                return Outcome::Recorded {
                    combo,
                    suppress_menu: false,
                };
            }
            return Outcome::PassThrough;
        }
        (self.entries.iter())
            .find(|entry| is_down && self.in_game && is_alone(vk) && entry.vk == vk)
            .map_or(Outcome::PassThrough, |entry| Outcome::Shared {
                index: entry.index,
            })
    }

    fn reconcile_modifiers(&mut self, time_ms: u32, is_async_down: impl Fn(u32) -> bool) -> u8 {
        let mut mask = 0u8;
        for (i, &(mod_vk, bit)) in MODIFIERS.iter().enumerate() {
            let (down, changed_at) = self.modifiers[i];
            let recent = time_ms.wrapping_sub(changed_at) <= MODIFIER_GRACE_MS;
            let active = if down {
                let is_hidden = bit == SHIFT && self.shift_hidden.is_some();
                if recent || is_hidden || is_async_down(mod_vk) {
                    true
                } else {
                    // Key-up was missed (UAC, Win+L, Alt+Tab, RDP).
                    self.modifiers[i] = (false, time_ms);
                    false
                }
            } else if !recent && is_async_down(mod_vk) {
                // Modifier was pressed while focus was on an elevated window.
                self.modifiers[i] = (true, time_ms);
                true
            } else {
                false
            };
            if active {
                mask |= bit;
            }
        }
        mask
    }

    fn record_key(&mut self, vk: u32, mods: u8, time_ms: u32) -> Option<String> {
        // Leave Escape and bare Backspace/Delete to the UI (cancel / clear),
        // and never intercept Alt+F4.
        if (vk == VK_ESCAPE && mods == 0)
            || ((vk == VK_BACK || vk == VK_DELETE) && mods == 0)
            || (vk == VK_F4 && mods == ALT)
        {
            return None;
        }
        let combo = combo_from_vk(vk, mods)?;
        self.held.push(Held {
            vk,
            time: time_ms,
            swallow: true,
        });
        Some(combo)
    }
}

/// Windows virtual-key code for a name produced by `render_combo(..., Desktop::Windows)`.
pub fn vk_from_name(name: &str) -> Option<u32> {
    let bytes = name.as_bytes();
    if bytes.len() == 1 && bytes[0].is_ascii_alphanumeric() {
        return Some(u32::from(bytes[0].to_ascii_uppercase()));
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u32>().ok())
        && (1..=24).contains(&n)
    {
        return Some(0x70 + n - 1);
    }
    if let Some(n) = name
        .strip_prefix("NUMPAD")
        .and_then(|n| n.parse::<u32>().ok())
        && n <= 9
    {
        return Some(0x60 + n);
    }
    Some(match name {
        "SPACE" => 0x20,
        "PRIOR" => 0x21,
        "NEXT" => 0x22,
        "END" => 0x23,
        "HOME" => 0x24,
        "LEFT" => 0x25,
        "UP" => 0x26,
        "RIGHT" => 0x27,
        "DOWN" => 0x28,
        "INSERT" => 0x2D,
        "DELETE" => 0x2E,
        "MULTIPLY" => 0x6A,
        "ADD" => 0x6B,
        "SUBTRACT" => 0x6D,
        "DECIMAL" => 0x6E,
        "DIVIDE" => 0x6F,
        "PAUSE" => 0x13,
        "SCROLL" => 0x91,
        "OEM_1" => 0xBA,
        "OEM_PLUS" => 0xBB,
        "OEM_COMMA" => 0xBC,
        "OEM_MINUS" => 0xBD,
        "OEM_PERIOD" => 0xBE,
        "OEM_2" => 0xBF,
        "OEM_3" => 0xC0,
        "OEM_4" => 0xDB,
        "OEM_5" => 0xDC,
        "OEM_6" => 0xDD,
        "OEM_7" => 0xDE,
        "OEM_102" => 0xE2,
        "RSHIFT" => VK_RSHIFT,
        "RCTRL" => VK_RCONTROL,
        _ => return None,
    })
}

/// Canonical hotkey key name (as accepted by [`crate::combination`]) for a
/// Windows virtual-key code.
pub fn name_from_vk(vk: u32) -> Option<String> {
    if (0x30..=0x39).contains(&vk) || (0x41..=0x5A).contains(&vk) {
        return Some((vk as u8 as char).to_string());
    }
    if (0x70..=0x87).contains(&vk) {
        return Some(format!("F{}", vk - 0x70 + 1));
    }
    if (0x60..=0x69).contains(&vk) {
        return Some(format!("Num{}", vk - 0x60));
    }
    Some(
        match vk {
            VK_RSHIFT => "RShift",
            VK_RCONTROL => "RCtrl",
            0x20 => "Space",
            0x21 => "PageUp",
            0x22 => "PageDown",
            0x23 => "End",
            0x24 => "Home",
            0x25 => "Left",
            0x26 => "Up",
            0x27 => "Right",
            0x28 => "Down",
            0x2D => "Insert",
            0x2E => "Delete",
            0x6A => "NumMultiply",
            0x6B => "NumAdd",
            0x6D => "NumSubtract",
            0x6E => "NumDecimal",
            0x6F => "NumDivide",
            0x13 => "Pause",
            0x91 => "ScrollLock",
            0xBA => "Semicolon",
            0xBB => "Equal",
            0xBC => "Comma",
            0xBD => "Minus",
            0xBE => "Period",
            0xBF => "Slash",
            0xC0 => "Grave",
            0xDB => "BracketLeft",
            0xDC => "Backslash",
            0xDD => "BracketRight",
            0xDE => "Quote",
            0xE2 => "IntlBackslash",
            _ => return None,
        }
        .to_owned(),
    )
}

/// Build a raw combination string (to validate via [`crate::combination`])
/// from a Windows virtual-key code and modifier mask.
pub fn combo_from_vk(vk: u32, mods: u8) -> Option<String> {
    let key = name_from_vk(vk)?;
    let mut text = String::new();
    for (bit, label) in [
        (CTRL, "Ctrl+"),
        (ALT, "Alt+"),
        (SHIFT, "Shift+"),
        (WIN, "Super+"),
    ] {
        if mods & bit != 0 {
            text.push_str(label);
        }
    }
    text.push_str(&key);
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Desktop, combination, named_keys, render_combo};

    #[test]
    fn every_supported_key_round_trips_through_windows_vk() {
        let keys = ('A'..='Z')
            .map(|c| c.to_string())
            .chain(('0'..='9').map(|c| c.to_string()))
            .chain((1..=24).map(|n| format!("F{n}")))
            .chain(named_keys().map(str::to_owned));
        for key in keys {
            let combo = format!("Ctrl+{key}");
            let rendered = render_combo(&combo, Desktop::Windows).unwrap();
            let win_key = rendered.rsplit('+').next().unwrap();
            let vk = vk_from_name(win_key).unwrap_or_else(|| panic!("no vk for {win_key}"));
            let back = name_from_vk(vk).unwrap_or_else(|| panic!("no name for vk {vk:#x}"));
            assert_eq!(
                combination(&format!("Ctrl+{back}")).unwrap().unwrap(),
                combo
            );
        }
    }

    #[test]
    fn matches_combos_swallows_repeats_and_fires_once_per_press() {
        let mut m = Matcher {
            entries: vec![Entry {
                vk: b'K' as u32,
                mods: CTRL | ALT,
                index: 3,
            }],
            ..Default::default()
        };
        let down_all = |vk| vk == VK_LCONTROL || vk == VK_LMENU;
        assert_eq!(
            m.on_key(VK_LCONTROL, true, false, 10, false, down_all),
            Outcome::PassThrough
        );
        assert_eq!(
            m.on_key(VK_LMENU, true, false, 20, false, down_all),
            Outcome::PassThrough
        );
        assert_eq!(
            m.on_key(b'K' as u32, true, false, 30, false, down_all),
            Outcome::Fired {
                index: 3,
                suppress_menu: true,
            }
        );
        // Auto-repeat is swallowed and does not refire.
        assert_eq!(
            m.on_key(b'K' as u32, true, false, 80, false, down_all),
            Outcome::Swallow
        );
        // Key-up is swallowed and releases held state.
        assert_eq!(
            m.on_key(b'K' as u32, false, true, 100, false, down_all),
            Outcome::Swallow
        );
        // Pressing again fires a second time.
        assert_eq!(
            m.on_key(b'K' as u32, true, false, 150, false, down_all),
            Outcome::Fired {
                index: 3,
                suppress_menu: true,
            }
        );
    }

    #[test]
    fn a_key_pressed_alone_runs_only_in_the_game_and_stays_the_games() {
        let mut m = Matcher {
            entries: vec![Entry {
                vk: VK_RSHIFT,
                mods: 0,
                index: 2,
            }],
            ..Default::default()
        };
        let press = |m: &mut Matcher, is_down, time| {
            m.on_key(VK_RSHIFT, is_down, !is_down, time, false, |_| false)
        };
        assert_eq!(press(&mut m, true, 10), Outcome::PassThrough);
        assert_eq!(press(&mut m, false, 20), Outcome::PassThrough);
        m.in_game = true;
        assert_eq!(press(&mut m, true, 30), Outcome::Shared { index: 2 });
        // Held, it repeats.
        assert_eq!(press(&mut m, true, 60), Outcome::PassThrough);
        assert_eq!(press(&mut m, false, 90), Outcome::PassThrough);
        assert_eq!(press(&mut m, true, 120), Outcome::Shared { index: 2 });
    }

    #[test]
    fn a_key_is_recorded_alone_unless_another_one_follows() {
        let mut m = Matcher {
            recording: true,
            capture_raw: true,
            ..Default::default()
        };
        let mut press = |vk, is_down, time| {
            let held = |key| key == VK_RSHIFT;
            m.on_key(vk, is_down, !is_down, time, true, held)
        };
        assert_eq!(press(VK_RSHIFT, true, 10), Outcome::PassThrough);
        assert_eq!(
            press(VK_RSHIFT, false, 20),
            Outcome::Recorded {
                combo: "RShift".into(),
                suppress_menu: false,
            }
        );
        press(VK_RSHIFT, true, 30);
        assert!(matches!(
            press(b'K' as u32, true, 40),
            Outcome::Recorded { combo, .. } if combo == "Shift+K"
        ));
        press(b'K' as u32, false, 50);
        assert_eq!(press(VK_RSHIFT, false, 60), Outcome::PassThrough);
        // The left one is for typing.
        press(VK_LSHIFT, true, 70);
        assert_eq!(press(VK_LSHIFT, false, 80), Outcome::PassThrough);
    }

    #[test]
    fn recovers_from_missed_modifier_and_held_key_ups() {
        let mut m = Matcher {
            entries: vec![Entry {
                vk: 0x74, // F5
                mods: 0,
                index: 0,
            }],
            ..Default::default()
        };
        // Simulate Alt pressed, then Alt key-up missed (e.g. Alt+Tab / UAC).
        m.on_key(VK_LMENU, true, false, 100, false, |_| true);
        // 500 ms later OS reports Alt is NOT down: F5 must still fire cleanly.
        assert_eq!(
            m.on_key(0x74, true, false, 600, false, |_| false),
            Outcome::Fired {
                index: 0,
                suppress_menu: false,
            }
        );
        // Simulate missed F5 key-up; 2 seconds later F5 must not stay stuck.
        assert_eq!(
            m.on_key(0x74, true, false, 2600, false, |_| false),
            Outcome::Fired {
                index: 0,
                suppress_menu: false,
            }
        );
    }

    #[test]
    fn generic_modifier_vks_and_elevated_sync_match() {
        let mut m = Matcher {
            entries: vec![Entry {
                vk: 0x70, // F1
                mods: CTRL,
                index: 1,
            }],
            ..Default::default()
        };
        // Generic VK_CONTROL (sent by some synthetic/RDP tools) works within grace window.
        m.on_key(VK_CONTROL, true, false, 100, false, |_| false);
        assert_eq!(
            m.on_key(0x70, true, false, 120, false, |_| false),
            Outcome::Fired {
                index: 1,
                suppress_menu: false,
            }
        );
        m.on_key(0x70, false, true, 130, false, |_| false);
        m.on_key(VK_CONTROL, false, true, 140, false, |_| false);
        // Modifier pressed while elevated (never seen by hook), synced via async state.
        assert_eq!(
            m.on_key(0x70, true, false, 500, false, |vk| vk == VK_LCONTROL),
            Outcome::Fired {
                index: 1,
                suppress_menu: false,
            }
        );
    }

    #[test]
    fn released_modifiers_and_late_modifiers_cannot_trigger_a_held_key() {
        for (side, generic, mods) in [
            (VK_RCONTROL, VK_CONTROL, CTRL),
            (VK_LSHIFT, VK_SHIFT, SHIFT),
            (VK_RMENU, VK_MENU, ALT),
        ] {
            let mut m = Matcher {
                entries: vec![Entry {
                    vk: 0x61,
                    mods,
                    index: 0,
                }],
                ..Default::default()
            };
            m.on_key(side, true, false, 200, false, |_| false);
            m.on_key(0x62, true, false, 350, false, |vk| {
                vk == generic || vk == side
            });
            m.on_key(side, false, true, 355, false, |_| false);
            assert_eq!(
                m.on_key(0x61, true, false, 360, false, |_| false),
                Outcome::PassThrough
            );
            m.on_key(side, true, false, 370, false, |_| false);
            assert_eq!(
                m.on_key(0x61, true, false, 380, false, |_| false),
                Outcome::PassThrough
            );
            assert_eq!(
                m.on_key(0x61, false, true, 390, false, |_| false),
                Outcome::PassThrough
            );
            assert!(matches!(
                m.on_key(0x61, true, false, 400, false, |_| false),
                Outcome::Fired { index: 0, .. }
            ));
        }
    }

    #[test]
    fn a_shared_key_reaches_the_game_and_fires_once() {
        let mut m = Matcher {
            entries: vec![Entry {
                vk: 0x70,
                mods: 0,
                index: 2,
            }],
            share: true,
            ..Default::default()
        };
        let mut press = |is_down: bool, at| m.on_key(0x70, is_down, !is_down, at, false, |_| false);
        assert_eq!(press(true, 10), Outcome::Shared { index: 2 });
        assert_eq!(press(true, 40), Outcome::PassThrough);
        assert_eq!(press(false, 60), Outcome::PassThrough);
        // Pressed where no hotkey runs, it stays without one while it's held.
        m.allowed = false;
        let mut press = |is_down: bool, at| m.on_key(0x70, is_down, !is_down, at, false, |_| false);
        assert_eq!(press(true, 80), Outcome::PassThrough);
        m.allowed = true;
        let mut press = |is_down: bool, at| m.on_key(0x70, is_down, !is_down, at, false, |_| false);
        assert_eq!(press(true, 100), Outcome::PassThrough);
        press(false, 120);
        assert_eq!(press(true, 140), Outcome::Shared { index: 2 });
    }

    #[test]
    fn a_keypad_number_is_the_same_without_num_lock_and_with_shift() {
        assert_eq!(pressed_key(0x23, 0x4F, false), 0x61);
        assert_eq!(pressed_key(0x2E, 0x53, false), 0x6E);
        // The real End, and one that a program sends without a scan code.
        assert_eq!(pressed_key(0x23, 0x4F, true), 0x23);
        assert_eq!(pressed_key(0x23, 0, false), 0x23);
        assert_eq!(pressed_key(0x61, 0x4F, false), 0x61);

        assert!(is_pretended(VK_LSHIFT, 0x22A));
        assert!(!is_pretended(VK_LSHIFT, 0x2A));
        let mut m = Matcher {
            entries: vec![Entry {
                vk: 0x61,
                mods: SHIFT,
                index: 0,
            }],
            ..Default::default()
        };
        m.on_key(VK_LSHIFT, true, false, 100, false, |_| false);
        // Held for long. Windows lets go of Shift before the key comes.
        m.hide_shift(true, 900);
        m.check_hidden_shift(0x23, 0x4F, false, 900);
        assert!(matches!(
            m.on_key(0x61, true, false, 900, false, |_| false),
            Outcome::Fired { index: 0, .. }
        ));
        m.on_key(0x61, false, true, 950, false, |_| false);
        // Really let go.
        m.on_key(VK_LSHIFT, false, true, 1000, false, |_| false);
        assert_eq!(
            m.on_key(0x61, true, false, 1200, false, |_| false),
            Outcome::PassThrough
        );
    }

    #[test]
    fn a_hidden_shift_ends_when_the_event_for_it_got_lost() {
        let press = |at: u32, (key, scan, extended): (u32, u32, bool)| {
            let vk = pressed_key(key, scan, extended);
            let mut m = Matcher {
                entries: vec![Entry {
                    vk,
                    mods: SHIFT,
                    index: 0,
                }],
                ..Default::default()
            };
            m.on_key(VK_LSHIFT, true, false, 100, false, |_| false);
            m.hide_shift(true, 900);
            m.check_hidden_shift(key, scan, extended, at);
            m.on_key(vk, true, false, at, false, |_| false)
        };
        let shifted = (0x23, 0x4F, false);
        assert!(matches!(press(1000, shifted), Outcome::Fired { .. }));
        // Too late, a 1 though Shift makes it an End, the real End, and F1.
        assert_eq!(press(5000, shifted), Outcome::PassThrough);
        for other in [(0x61, 0x4F, false), (0x23, 0x4F, true), (0x70, 0x3B, false)] {
            assert_eq!(press(1000, other), Outcome::PassThrough);
        }

        // It stays hidden while a key of the keypad repeats.
        let mut m = Matcher::default();
        m.hide_shift(true, 0);
        for at in [1000, 2000, 3000] {
            m.check_hidden_shift(0x23, 0x4F, false, at);
        }
        assert!(m.shift_hidden.is_some());
    }

    #[test]
    fn recording_captures_numpad_and_super_only_when_app_foreground() {
        let mut m = Matcher {
            recording: true,
            capture_raw: true,
            ..Default::default()
        };
        // Background press is not captured.
        assert_eq!(
            m.on_key(0x65, true, false, 10, false, |_| false),
            Outcome::PassThrough
        );
        // Foreground Num5 is captured cleanly.
        assert_eq!(
            m.on_key(0x65, true, false, 20, true, |_| false),
            Outcome::Recorded {
                combo: "Num5".into(),
                suppress_menu: false,
            }
        );
        // Escape and bare Backspace pass through to UI.
        assert_eq!(
            m.on_key(VK_ESCAPE, true, false, 30, true, |_| false),
            Outcome::PassThrough
        );
        assert_eq!(
            m.on_key(VK_BACK, true, false, 40, true, |_| false),
            Outcome::PassThrough
        );
        // Super+K is captured with menu suppression.
        m.on_key(VK_LWIN, true, false, 50, true, |vk| vk == VK_LWIN);
        assert_eq!(
            m.on_key(b'K' as u32, true, false, 60, true, |vk| vk == VK_LWIN),
            Outcome::Recorded {
                combo: "Super+K".into(),
                suppress_menu: true,
            }
        );
    }
}
