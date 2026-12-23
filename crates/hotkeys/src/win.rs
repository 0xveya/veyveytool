use anyhow::{Result, bail};
use std::sync::{Mutex, OnceLock, mpsc::Sender};
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RCONTROL, VK_RMENU,
            VK_RSHIFT, VK_RWIN,
        },
        WindowsAndMessaging::{
            CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, MSG,
            SetWindowsHookExW, TranslateMessage, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP,
            WM_SYSKEYDOWN, WM_SYSKEYUP,
        },
    },
};

pub const CTRL: u8 = 1;
pub const ALT: u8 = 2;
pub const SHIFT: u8 = 4;
pub const WIN: u8 = 8;

#[derive(Clone, Copy)]
pub struct Entry {
    pub vk: u32,
    pub mods: u8,
    pub index: usize,
}

const MODIFIERS: [(u16, u8); 8] = [
    (VK_LCONTROL, CTRL),
    (VK_RCONTROL, CTRL),
    (VK_LMENU, ALT),
    (VK_RMENU, ALT),
    (VK_LSHIFT, SHIFT),
    (VK_RSHIFT, SHIFT),
    (VK_LWIN, WIN),
    (VK_RWIN, WIN),
];

struct Table {
    generation: u64,
    entries: Vec<Entry>,
    sender: Option<Sender<usize>>,
    /// Trigger keys currently held after a match: swallow their repeats
    /// and key-up, and fire only once per press.
    held: Vec<u32>,
    modifiers: [bool; MODIFIERS.len()],
    recording: bool,
}

fn table() -> &'static Mutex<Table> {
    static TABLE: OnceLock<Mutex<Table>> = OnceLock::new();
    TABLE.get_or_init(|| {
        Mutex::new(Table {
            generation: 0,
            entries: Vec::new(),
            sender: None,
            held: Vec::new(),
            modifiers: [false; MODIFIERS.len()],
            recording: false,
        })
    })
}

/// Windows virtual-key code for a name produced by `render_combo`.
pub fn vk(name: &str) -> Option<u32> {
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
        _ => return None,
    })
}

pub fn recording(active: bool) {
    if let Ok(mut table) = table().lock() {
        table.recording = active;
    }
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for WH_KEYBOARD_LL with HC_ACTION, lparam points to a
        // KBDLLHOOKSTRUCT owned by the system for this call.
        let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        let message = wparam as u32;
        let is_down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
        let is_up = message == WM_KEYUP || message == WM_SYSKEYUP;
        if let Ok(mut table) = table().lock() {
            // Async key state may still be stale inside the low-level hook.
            // Keep both sides separately so releasing one leaves the other held.
            if let Some(i) = MODIFIERS
                .iter()
                .position(|&(vk, _)| u32::from(vk) == info.vkCode)
            {
                table.modifiers[i] = is_down;
            }
            if is_up && let Some(i) = table.held.iter().position(|v| *v == info.vkCode) {
                table.held.remove(i);
                return 1;
            }
            if is_down {
                if table.held.contains(&info.vkCode) {
                    return 1; // auto-repeat of a matched trigger
                }
                let mods = MODIFIERS
                    .iter()
                    .zip(table.modifiers)
                    .filter_map(|(&(_, bit), down)| down.then_some(bit))
                    .fold(0, |mask, bit| mask | bit);
                if !table.recording
                    && let Some(entry) = table
                        .entries
                        .iter()
                        .find(|e| e.vk == info.vkCode && e.mods == mods)
                        .copied()
                {
                    if let Some(sender) = &table.sender {
                        let _ = sender.send(entry.index);
                    }
                    table.held.push(info.vkCode);
                    return 1;
                }
            }
        }
    }
    // SAFETY: forwarding the unmodified arguments to the next hook.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

/// Install the hook thread once, then swap in `entries`.
pub fn install(entries: Vec<Entry>, sender: Sender<usize>) -> Result<u64> {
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
                    unsafe { GetAsyncKeyState(i32::from(vk)) < 0 }
                });
                if let Ok(mut table) = table().lock() {
                    table.modifiers = initial;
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
    let mut table = table()
        .lock()
        .map_err(|_| anyhow::anyhow!("Hotkey table poisoned"))?;
    table.generation += 1;
    table.entries = entries;
    table.sender = Some(sender);
    Ok(table.generation)
}

/// Disable the table installed as `generation`, if it is still current.
pub fn retire(generation: u64) {
    if let Ok(mut table) = table().lock()
        && table.generation == generation
    {
        table.entries.clear();
        table.sender = None;
    }
}
