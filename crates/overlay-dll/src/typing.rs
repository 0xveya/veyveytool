//! What is typed while the game doesn't get the keyboard, in the player's own
//! keyboard layout.
use crate::block::unblocked;
use veyveytool_overlay::InputState;
use windows::Win32::{
    Foundation::HWND,
    UI::{
        Input::KeyboardAndMouse::{
            GetKeyState, GetKeyboardLayout, MAPVK_VK_TO_VSC, MapVirtualKeyExW, ToUnicodeEx,
            VK_CAPITAL,
        },
        WindowsAndMessaging::GetWindowThreadProcessId,
    },
};

const SHIFT: u8 = 0x10;
const CONTROL: u8 = 0x11;
const ALT: u8 = 0x12;
const WINDOWS: [u8; 2] = [0x5b, 0x5c];
/// Leaves accents that wait for their letter alone.
const KEEP_STATE: u32 = 1 << 2;

#[derive(Default)]
pub struct Typing {
    /// What was held at the last look, if there was one.
    held: Option<InputState>,
}

impl Typing {
    /// What was typed since the last look. Nobody types while there's no
    /// window.
    pub fn look(&mut self, now: &InputState, window: Option<HWND>) -> String {
        let Some(window) = window else {
            self.held = None;
            return String::new();
        };
        let Some(before) = self.held.replace(*now) else {
            return String::new();
        };
        // Shortcuts type nothing. Control with Alt is AltGr.
        let is_shortcut =
            now.key(CONTROL) != now.key(ALT) || WINDOWS.into_iter().any(|key| now.key(key));
        if is_shortcut {
            return String::new();
        }
        (1..=254)
            .filter(|key| now.key(*key) && !before.key(*key))
            .filter_map(|key| typed(key, now, window))
            .collect()
    }
}

/// The character of a key with what else is held.
fn typed(key: u8, held: &InputState, window: HWND) -> Option<char> {
    let mut state = [0; 256];
    for with in [SHIFT, CONTROL, ALT, key] {
        if held.key(with) {
            state[usize::from(with)] = 0x80;
        }
    }
    // SAFETY: plain calls; the buffers are as long as they say.
    let text = unsafe {
        let is_locked = unblocked(|| GetKeyState(VK_CAPITAL.0.into())) & 1 != 0;
        state[usize::from(VK_CAPITAL.0)] = is_locked.into();
        let layout = Some(GetKeyboardLayout(GetWindowThreadProcessId(window, None)));
        let scan = MapVirtualKeyExW(key.into(), MAPVK_VK_TO_VSC, layout);
        let mut text = [0; 8];
        let count = ToUnicodeEx(key.into(), scan, &state, &mut text, KEEP_STATE, layout);
        // Accents that wait are negative.
        text[..usize::try_from(count).ok()?.min(8)].to_vec()
    };
    let c = char::decode_utf16(text).next()?.ok()?;
    (!c.is_control()).then_some(c)
}
