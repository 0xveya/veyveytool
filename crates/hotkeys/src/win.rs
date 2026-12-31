use crate::matcher::{MODIFIERS, Matcher, Outcome, is_alone, is_pretended, pressed_key};
use crate::{GAME, Rules};
use anyhow::{Result, bail};
use std::sync::{Mutex, OnceLock, atomic::Ordering, mpsc::Sender};
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentProcessId},
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
            RegisterHotKey, SendInput, UnregisterHotKey,
        },
        WindowsAndMessaging::{
            CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW,
            GetWindowThreadProcessId, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, MSG,
            SetWindowsHookExW, TranslateMessage, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP,
            WM_SYSKEYDOWN, WM_SYSKEYUP,
        },
    },
};

pub use crate::matcher::{ALT, CTRL, Entry, SHIFT, WIN, vk_from_name as vk};

/// Marker placed in `dwExtraInfo` on synthetic `VK_NONAME` menu-suppression
/// events so our hook forwards them immediately without touching state.
const SUPPRESS_TAG: usize = 0x5645_5956;
/// Unassigned virtual key injected on key-up to cancel Windows' bare Alt menu
/// bar / Win Start Menu activation after swallowing an Alt+ or Win+ hotkey.
const VK_NONAME: u16 = 0xFC;

struct Table {
    generation: u64,
    /// Hotkeys only run while the attached game has the focus.
    only_in_game: bool,
    matcher: Matcher,
    sender: Option<Sender<usize>>,
    recorder: Option<Sender<String>>,
}

fn table() -> &'static Mutex<Table> {
    static TABLE: OnceLock<Mutex<Table>> = OnceLock::new();
    TABLE.get_or_init(|| {
        Mutex::new(Table {
            generation: 0,
            only_in_game: false,
            matcher: Matcher::default(),
            sender: None,
            recorder: None,
        })
    })
}

/// The process whose window has the focus.
fn foreground() -> Option<u32> {
    // SAFETY: GetForegroundWindow takes no pointers and returns null if none.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return None;
    }
    let mut pid = 0u32;
    // SAFETY: hwnd is non-null and pid is a valid writable u32.
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    (pid != 0).then_some(pid)
}

fn app_is_foreground() -> bool {
    // SAFETY: GetCurrentProcessId takes no arguments and cannot fail.
    foreground() == Some(unsafe { GetCurrentProcessId() })
}

/// Whether the attached game has the focus. There may be none, as hits can be
/// counted by hand in any game.
fn game_is_foreground() -> bool {
    match GAME.load(Ordering::Relaxed) {
        0 => true,
        game => foreground() == Some(game),
    }
}

fn suppress_alt_win_menu() {
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VK_NONAME,
                wScan: 0,
                dwFlags: KEYEVENTF_KEYUP,
                time: 0,
                dwExtraInfo: SUPPRESS_TAG,
            },
        },
    };
    // SAFETY: `input` is a valid initialized `INPUT` struct of size `size_of::<INPUT>()`.
    unsafe {
        SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
    }
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for WH_KEYBOARD_LL with HC_ACTION, lparam points to a
        // KBDLLHOOKSTRUCT owned by the system for this call.
        let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        if info.dwExtraInfo == SUPPRESS_TAG {
            // SAFETY: forwarding our own menu-suppression event untouched.
            return unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) };
        }
        let message = wparam as u32;
        let is_down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
        let is_up = message == WM_KEYUP || message == WM_SYSKEYUP;
        let outcome = if let Ok(mut table) = table().lock() {
            let is_ours = table.matcher.capture_raw && is_down && app_is_foreground();
            let outcome = if is_pretended(info.vkCode, info.scanCode) {
                table.matcher.hide_shift(is_up, info.time);
                Outcome::PassThrough
            } else {
                let is_extended = info.flags & LLKHF_EXTENDED != 0;
                if is_down {
                    let (vk, scan) = (info.vkCode, info.scanCode);
                    (table.matcher).check_hidden_shift(vk, scan, is_extended, info.time);
                }
                let vk = pressed_key(info.vkCode, info.scanCode, is_extended);
                if is_down && table.only_in_game && table.matcher.has(vk) {
                    table.matcher.allowed = game_is_foreground();
                }
                if is_down && is_alone(vk) && table.matcher.has(vk) {
                    let game = GAME.load(Ordering::Relaxed);
                    table.matcher.in_game = game != 0 && foreground() == Some(game);
                }
                (table.matcher).on_key(vk, is_down, is_up, info.time, is_ours, |vk| {
                    // SAFETY: all modifier entries are valid virtual-key codes.
                    unsafe { GetAsyncKeyState(vk as i32) < 0 }
                })
            };
            match &outcome {
                Outcome::Fired { index, .. } | Outcome::Shared { index } => {
                    if let Some(sender) = &table.sender {
                        let _ = sender.send(*index);
                    }
                }
                Outcome::Recorded { combo, .. } => {
                    if let Some(recorder) = &table.recorder {
                        let _ = recorder.send(combo.clone());
                    }
                }
                Outcome::PassThrough | Outcome::Swallow => {}
            }
            outcome
        } else {
            Outcome::PassThrough
        };
        match outcome {
            Outcome::PassThrough | Outcome::Shared { .. } => {}
            // A key pressed alone is known when it's let go of, and Windows
            // has to hear of that.
            Outcome::Recorded { .. } if is_up => {}
            Outcome::Swallow => return 1,
            Outcome::Fired { suppress_menu, .. } | Outcome::Recorded { suppress_menu, .. } => {
                if suppress_menu {
                    suppress_alt_win_menu();
                }
                return 1;
            }
        }
    }
    // SAFETY: forwarding the unmodified arguments to the next hook.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

fn ensure_hook_thread() -> Result<()> {
    static STARTED: OnceLock<Result<(), String>> = OnceLock::new();
    let started = STARTED.get_or_init(|| {
        let (ready, wait) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("veyveytool-hotkeys".into())
            .spawn(move || {
                // SAFETY: installs a process-wide low-level hook whose
                // callback only touches the table above; the message loop
                // below keeps it serviced for the life of the process.
                let handle = unsafe {
                    SetWindowsHookExW(
                        WH_KEYBOARD_LL,
                        Some(hook),
                        GetModuleHandleW(std::ptr::null()),
                        0,
                    )
                };
                if handle.is_null() {
                    let _ = ready.send(Err(std::io::Error::last_os_error()));
                    return;
                }
                // Include modifiers already held when listening starts.
                let initial = MODIFIERS.map(|(vk, _)| {
                    // SAFETY: all entries are valid virtual keys.
                    unsafe { GetAsyncKeyState(vk as i32) < 0 }
                });
                if let Ok(mut table) = table().lock() {
                    table.matcher.seed_modifiers(initial, 0);
                }
                let _ = ready.send(Ok(()));
                // SAFETY: all zeros is a valid `MSG`.
                let mut msg: MSG = unsafe { std::mem::zeroed() };
                // SAFETY: standard message pump for this thread.
                while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
                    // SAFETY: `GetMessageW` filled in `msg`.
                    unsafe {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        match wait.recv() {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(format!("Install keyboard hook: {error}")),
            _ => Err("Could not install the keyboard hook".into()),
        }
    });
    if let Err(error) = started {
        bail!("{error}");
    }
    Ok(())
}

/// Whether another program registered these keys with Windows. Ours still get
/// them first, so it doesn't any more.
pub fn is_registered(vk: u32, held: u8) -> bool {
    use windows_sys::Win32::{
        Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, GetLastError},
        UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN},
    };
    const ID: i32 = 0x5645;
    let flags = [
        (ALT, MOD_ALT),
        (CTRL, MOD_CONTROL),
        (SHIFT, MOD_SHIFT),
        (WIN, MOD_WIN),
    ];
    let flags = (flags.into_iter())
        .filter(|(key, _)| held & key != 0)
        .fold(0, |flags, (_, flag)| flags | flag);
    // SAFETY: without a window the registration belongs to this thread, which
    // takes it back at once.
    unsafe {
        if RegisterHotKey(std::ptr::null_mut(), ID, flags, vk) == 0 {
            return GetLastError() == ERROR_HOTKEY_ALREADY_REGISTERED;
        }
        UnregisterHotKey(std::ptr::null_mut(), ID);
    }
    false
}

pub fn recording(active: bool) {
    if let Ok(mut table) = table().lock() {
        table.matcher.recording = active;
        if !active {
            table.matcher.capture_raw = false;
            table.recorder = None;
        }
        table.matcher.clear_held();
    }
}

/// Start capturing raw combinations directly from the Windows low-level hook
/// while our window is foreground (needed for Numpad, Pause, ScrollLock and
/// Win+* shortcuts that GPUI drops or Windows intercepts).
pub fn start_recording(sender: Sender<String>) -> Result<()> {
    ensure_hook_thread()?;
    let mut table = table()
        .lock()
        .map_err(|_| anyhow::anyhow!("Hotkey table poisoned"))?;
    table.matcher.recording = true;
    table.matcher.capture_raw = true;
    table.matcher.clear_held();
    table.recorder = Some(sender);
    Ok(())
}

/// Install the hook thread once, then swap in `entries`.
pub fn install(entries: Vec<Entry>, rules: Rules, sender: Sender<usize>) -> Result<u64> {
    ensure_hook_thread()?;
    let mut table = table()
        .lock()
        .map_err(|_| anyhow::anyhow!("Hotkey table poisoned"))?;
    table.generation += 1;
    table.matcher.entries = entries;
    table.matcher.share = rules.share;
    table.matcher.allowed = true;
    table.only_in_game = rules.only_in_game;
    table.matcher.clear_held();
    table.sender = Some(sender);
    Ok(table.generation)
}

/// Disable the table installed as `generation`, if it is still current.
pub fn retire(generation: u64) {
    if let Ok(mut table) = table().lock()
        && table.generation == generation
    {
        table.matcher.entries.clear();
        table.matcher.clear_held();
        table.sender = None;
    }
}

#[cfg(test)]
#[path = "win_test.rs"]
mod tests;
