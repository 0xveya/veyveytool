//! What the keys of a Wayland keyboard mean, from libxkbcommon.
use crate::Modifiers;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::ptr::NonNull;

#[link(name = "xkbcommon")]
unsafe extern "C" {
    fn xkb_context_new(flags: c_int) -> *mut c_void;
    fn xkb_context_unref(context: *mut c_void);
    fn xkb_keymap_new_from_string(
        context: *mut c_void,
        text: *const c_char,
        format: c_int,
        flags: c_int,
    ) -> *mut c_void;
    fn xkb_keymap_unref(keymap: *mut c_void);
    fn xkb_state_new(keymap: *mut c_void) -> *mut c_void;
    fn xkb_state_unref(state: *mut c_void);
    fn xkb_state_key_get_one_sym(state: *mut c_void, key: u32) -> u32;
    fn xkb_state_update_mask(
        state: *mut c_void,
        pressed: u32,
        latched: u32,
        locked: u32,
        pressed_layout: u32,
        latched_layout: u32,
        locked_layout: u32,
    ) -> c_int;
    fn xkb_state_mod_name_is_active(state: *mut c_void, name: *const c_char, kind: c_int) -> c_int;
}

/// `XKB_STATE_MODS_EFFECTIVE`.
const EFFECTIVE: c_int = 1 << 3;

pub(super) struct Keymap(NonNull<c_void>);

impl Drop for Keymap {
    fn drop(&mut self) {
        // SAFETY: this was the only reference to the state.
        unsafe { xkb_state_unref(self.0.as_ptr()) }
    }
}

impl Keymap {
    /// Reads the text that the compositor put in `file`.
    pub fn read(file: &File, size: u32) -> Option<Self> {
        // The compositor wrote it, so the file may be at its end.
        let mut text = vec![0; size as usize];
        file.read_exact_at(&mut text, 0).ok()?;
        let text = CStr::from_bytes_until_nul(&text).ok()?;
        // SAFETY: every pointer comes from the call before, was checked and is
        // given back once. The keymap keeps the context, the state the keymap.
        unsafe {
            let context = NonNull::new(xkb_context_new(0))?.as_ptr();
            // Version 1 of the text format, the only one there is.
            let keymap = xkb_keymap_new_from_string(context, text.as_ptr(), 1, 0);
            xkb_context_unref(context);
            let keymap = NonNull::new(keymap)?.as_ptr();
            let state = NonNull::new(xkb_state_new(keymap));
            xkb_keymap_unref(keymap);
            state.map(Self)
        }
    }

    /// The symbol of a key as the kernel counts them.
    pub fn symbol(&self, key: u32) -> u32 {
        // SAFETY: the state is valid; keys it doesn't know have no symbol.
        unsafe { xkb_state_key_get_one_sym(self.0.as_ptr(), key + 8) }
    }

    /// Follows the compositor, which says which modifiers are pressed, latched
    /// and locked and which layout is on.
    pub fn update(&mut self, [pressed, latched, locked, layout]: [u32; 4]) {
        // SAFETY: the state is valid and nobody else has it.
        unsafe {
            xkb_state_update_mask(self.0.as_ptr(), pressed, latched, locked, 0, 0, layout);
        }
    }

    pub fn modifiers(&self) -> Modifiers {
        let is_on = |name: &CStr| {
            // SAFETY: the state and the name are valid.
            unsafe { xkb_state_mod_name_is_active(self.0.as_ptr(), name.as_ptr(), EFFECTIVE) > 0 }
        };
        Modifiers {
            shift: is_on(c"Shift"),
            other: is_on(c"Control") || is_on(c"Mod1") || is_on(c"Mod4"),
        }
    }
}
