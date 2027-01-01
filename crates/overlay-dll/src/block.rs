//! Keeps what the player presses from the game while the app has it.
//!
//! Swallowing window messages isn't enough: these games ask XInput,
//! DirectInput and Windows itself for the state of the pad, the keyboard and
//! the mouse. While a device is blocked, those answers say that nothing is
//! pressed.
use hudhook::mh::{MH_CreateHook, MH_DisableHook, MH_EnableHook, MH_STATUS};
use std::{
    cell::Cell,
    ffi::c_void,
    ptr::{null, null_mut},
    sync::atomic::{AtomicPtr, AtomicU32, Ordering},
    time::{Duration, Instant},
};
use veyveytool_overlay::protocol as p;
use windows::{
    Win32::{
        Foundation::HINSTANCE,
        System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
        UI::Input::XboxController::{XINPUT_GAMEPAD, XINPUT_STATE},
    },
    core::{BOOL, GUID, HRESULT, PCSTR, PCWSTR, s, w},
};

/// The `CONTROL_BLOCK_*` flags in force.
static BLOCKED: AtomicU32 = AtomicU32::new(0);
/// Calls that are inside one of the hooks, which have to be out of it before
/// the module goes away.
static INSIDE: AtomicU32 = AtomicU32::new(0);
/// How far the mouse went, as DirectInput told a game that didn't get it.
static PUSHED: AtomicU32 = AtomicU32::new(0);

thread_local! {
    /// The overlay itself is asking.
    static OWN: Cell<bool> = const { Cell::new(false) };
}

/// Runs `ask` with the real answers.
pub fn unblocked<T>(ask: impl FnOnce() -> T) -> T {
    let before = OWN.replace(true);
    let answer = ask();
    OWN.set(before);
    answer
}

pub fn is_own() -> bool {
    OWN.get()
}

/// How far the mouse was moved since the last call, if the game asks
/// DirectInput.
pub fn take_pushed() -> u32 {
    PUSHED.swap(0, Ordering::Relaxed)
}

fn is_blocked(flag: u32) -> bool {
    BLOCKED.load(Ordering::Relaxed) & flag != 0 && !OWN.get()
}

/// Counts a call in and out.
pub struct Inside;
impl Inside {
    pub fn new() -> Self {
        INSIDE.fetch_add(1, Ordering::AcqRel);
        Self
    }
}
impl Drop for Inside {
    fn drop(&mut self) {
        INSIDE.fetch_sub(1, Ordering::AcqRel);
    }
}

/// A function that several libraries have a copy of, each hooked by the
/// detour in the same place of a list.
pub struct Original(AtomicPtr<c_void>);
impl Original {
    pub const fn new() -> Self {
        Self(AtomicPtr::new(null_mut()))
    }
    pub fn get(&self) -> *mut c_void {
        self.0.load(Ordering::Acquire)
    }
}

type PadState = unsafe extern "system" fn(u32, *mut XINPUT_STATE) -> u32;
type DeviceState = unsafe extern "system" fn(*mut c_void, u32, *mut c_void) -> HRESULT;
type DeviceData =
    unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *mut u32, u32) -> HRESULT;

/// `XInputGetState` or its unofficial twin that also tells the guide button.
unsafe extern "system" fn pad_state<const N: usize>(index: u32, state: *mut XINPUT_STATE) -> u32 {
    let _inside = Inside::new();
    // SAFETY: the hook is only enabled once its original is stored.
    let answer = unsafe {
        let original: PadState = std::mem::transmute(PADS[N].get());
        original(index, state)
    };
    if answer == 0 && !state.is_null() && is_blocked(p::CONTROL_BLOCK_GAMEPAD) {
        // SAFETY: just filled in by the original.
        unsafe { (*state).Gamepad = XINPUT_GAMEPAD::default() };
    }
    answer
}

/// The start of `DIDEVCAPS`.
#[repr(C)]
#[derive(Default)]
struct Capabilities {
    size: u32,
    flags: u32,
    kind: u32,
    rest: [u32; 8],
}

/// The flag that blocks a DirectInput device, by what kind it says it is.
///
/// # Safety
/// `device` is an `IDirectInputDevice8`.
unsafe fn flag_of(device: *mut c_void) -> u32 {
    const GET_CAPABILITIES: usize = 3;
    let mut about = Capabilities {
        size: size_of::<Capabilities>() as u32,
        ..Default::default()
    };
    // SAFETY: as promised by the caller.
    let known = unsafe {
        let get: unsafe extern "system" fn(*mut c_void, *mut Capabilities) -> HRESULT =
            std::mem::transmute(method(device, GET_CAPABILITIES));
        get(device, &mut about)
    };
    match about.kind & 0xff {
        _ if known.is_err() => 0,
        0x12 => p::CONTROL_BLOCK_MOUSE,
        0x13 => p::CONTROL_BLOCK_KEYBOARD,
        _ => p::CONTROL_BLOCK_GAMEPAD,
    }
}

/// `DIERR_INPUTLOST`: what a pad says that was unplugged. A state of zeros
/// would be a stick held in a corner.
const LOST: HRESULT = HRESULT(0x8007_001e_u32 as i32);

fn anything_blocked() -> bool {
    BLOCKED.load(Ordering::Relaxed)
        & (p::CONTROL_BLOCK_GAMEPAD | p::CONTROL_BLOCK_KEYBOARD | p::CONTROL_BLOCK_MOUSE)
        != 0
}

unsafe extern "system" fn device_state<const N: usize>(
    device: *mut c_void,
    size: u32,
    state: *mut c_void,
) -> HRESULT {
    let _inside = Inside::new();
    // SAFETY: the hook is only enabled once its original is stored.
    let answer = unsafe {
        let original: DeviceState = std::mem::transmute(STATES[N].get());
        original(device, size, state)
    };
    if answer.is_err() || state.is_null() || !anything_blocked() {
        return answer;
    }
    // SAFETY: the game called this method on it.
    let flag = unsafe { flag_of(device) };
    if !is_blocked(flag) {
        return answer;
    }
    if flag == p::CONTROL_BLOCK_MOUSE && size >= 8 {
        // SAFETY: a mouse's state starts with its two ways.
        let by = unsafe { state.cast::<[i32; 2]>().read_unaligned() };
        let by = by[0].unsigned_abs().saturating_add(by[1].unsigned_abs());
        PUSHED.fetch_add(by.min(1000), Ordering::Relaxed);
    }
    // SAFETY: the original just filled in this many bytes.
    unsafe { state.cast::<u8>().write_bytes(0, size as usize) };
    match flag {
        p::CONTROL_BLOCK_GAMEPAD => LOST,
        _ => answer,
    }
}

unsafe extern "system" fn device_data<const N: usize>(
    device: *mut c_void,
    size: u32,
    data: *mut c_void,
    count: *mut u32,
    flags: u32,
) -> HRESULT {
    let _inside = Inside::new();
    // SAFETY: the hook is only enabled once its original is stored. The
    // events are taken out of the queue even when nobody gets them.
    let answer = unsafe {
        let original: DeviceData = std::mem::transmute(DATA[N].get());
        original(device, size, data, count, flags)
    };
    // SAFETY: the game called this method on it, with a count to fill in.
    unsafe {
        if answer.is_ok() && !count.is_null() && anything_blocked() && is_blocked(flag_of(device)) {
            *count = 0;
        }
    }
    answer
}

type KeyState = unsafe extern "system" fn(i32) -> i16;
type KeyboardState = unsafe extern "system" fn(*mut u8) -> BOOL;

/// The flag that blocks a virtual key: mouse buttons have codes, too.
fn flag_of_key(key: usize) -> u32 {
    match key {
        1 | 2 | 4..=6 => p::CONTROL_BLOCK_MOUSE,
        _ => p::CONTROL_BLOCK_KEYBOARD,
    }
}

/// `GetAsyncKeyState` or `GetKeyState`.
unsafe extern "system" fn key_state<const N: usize>(key: i32) -> i16 {
    let _inside = Inside::new();
    // SAFETY: the hook is only enabled once its original is stored.
    let answer = unsafe {
        let original: KeyState = std::mem::transmute(KEYS[N].get());
        original(key)
    };
    if is_blocked(flag_of_key(key as usize)) {
        0
    } else {
        answer
    }
}

unsafe extern "system" fn keyboard_state(keys: *mut u8) -> BOOL {
    let _inside = Inside::new();
    // SAFETY: the hook is only enabled once its original is stored.
    let answer = unsafe {
        let original: KeyboardState = std::mem::transmute(KEYBOARD.get());
        original(keys)
    };
    if answer.as_bool() && !keys.is_null() && anything_blocked() {
        // SAFETY: the original just filled in the state of all 256 keys.
        let keys = unsafe { &mut *keys.cast::<[u8; 256]>() };
        hide_keys(keys, is_blocked);
    }
    answer
}

/// Let go of every key whose flag is blocked.
fn hide_keys(keys: &mut [u8; 256], is_blocked: impl Fn(u32) -> bool) {
    for (key, state) in keys.iter_mut().enumerate() {
        if is_blocked(flag_of_key(key)) {
            *state = 0;
        }
    }
}

static KEYS: [Original; 2] = [const { Original::new() }; 2];
static KEYBOARD: Original = Original::new();
static PADS: [Original; 6] = [const { Original::new() }; 6];
static STATES: [Original; 4] = [const { Original::new() }; 4];
static DATA: [Original; 4] = [const { Original::new() }; 4];

/// The function in a slot of a COM object's table.
///
/// # Safety
/// `object` is a COM object with at least that many methods.
unsafe fn method(object: *mut c_void, slot: usize) -> *mut c_void {
    // SAFETY: as promised by the caller.
    unsafe { *(*object.cast::<*const *mut c_void>()).add(slot) }
}

/// # Safety
/// `object` is a COM object the caller has a reference to.
unsafe fn release(object: *mut c_void) {
    // SAFETY: as promised by the caller.
    unsafe {
        let release: unsafe extern "system" fn(*mut c_void) -> u32 =
            std::mem::transmute(method(object, 2));
        release(object);
    }
}

/// `GetDeviceState` and `GetDeviceData` of DirectInput's devices, if the game
/// has it loaded. They're found on devices made only to look.
fn device_methods(module: HINSTANCE) -> Vec<[*mut c_void; 2]> {
    type Create = unsafe extern "system" fn(
        HINSTANCE,
        u32,
        *const GUID,
        *mut *mut c_void,
        *const c_void,
    ) -> HRESULT;
    type CreateDevice = unsafe extern "system" fn(
        *mut c_void,
        *const GUID,
        *mut *mut c_void,
        *const c_void,
    ) -> HRESULT;
    const VERSION: u32 = 0x0800;
    // IID_IDirectInput8W and IID_IDirectInput8A.
    const INTERFACES: [GUID; 2] = [
        GUID::from_u128(0xbf798031_483a_4da2_aa99_5d64ed369700),
        GUID::from_u128(0xbf798030_483a_4da2_aa99_5d64ed369700),
    ];
    // GUID_SysKeyboard and GUID_SysMouse.
    const DEVICES: [GUID; 2] = [
        GUID::from_u128(0x6f1d2b61_d5a0_11cf_bfc7_444553540000),
        GUID::from_u128(0x6f1d2b60_d5a0_11cf_bfc7_444553540000),
    ];
    let mut found = Vec::new();
    // SAFETY: documented signatures; every object is released once.
    unsafe {
        let Ok(library) = GetModuleHandleW(w!("dinput8.dll")) else {
            return found;
        };
        let Some(create) = GetProcAddress(library, s!("DirectInput8Create")) else {
            return found;
        };
        let create: Create = std::mem::transmute(create);
        for interface in &INTERFACES {
            let mut input = null_mut();
            if create(module, VERSION, interface, &mut input, null()).is_err() || input.is_null() {
                continue;
            }
            let create_device: CreateDevice = std::mem::transmute(method(input, 3));
            for kind in &DEVICES {
                let mut device = null_mut();
                if create_device(input, kind, &mut device, null()).is_ok() && !device.is_null() {
                    let methods = [method(device, 9), method(device, 10)];
                    if !found.contains(&methods) {
                        found.push(methods);
                    }
                    release(device);
                }
            }
            release(input);
        }
    }
    found
}

/// The copies of `XInputGetState` in the process.
fn pad_functions() -> Vec<*mut c_void> {
    const LIBRARIES: [PCWSTR; 3] = [
        w!("xinput1_4.dll"),
        w!("xinput1_3.dll"),
        w!("xinput9_1_0.dll"),
    ];
    // `XInputGetStateEx` has a number but no name.
    let names = [s!("XInputGetState"), PCSTR(100 as _)];
    let mut found = Vec::new();
    for library in LIBRARIES {
        // SAFETY: plain lookups of modules that are already loaded.
        unsafe {
            let Ok(library) = GetModuleHandleW(library) else {
                continue;
            };
            for name in names {
                if let Some(function) = GetProcAddress(library, name) {
                    let function = function as *mut c_void;
                    if !found.contains(&function) {
                        found.push(function);
                    }
                }
            }
        }
    }
    found
}

#[derive(Default)]
pub struct Blocker {
    /// The addresses of what is hooked. `None` until something is to be
    /// blocked: most people never do.
    targets: Option<Vec<usize>>,
}

impl Blocker {
    /// Block the devices of these `CONTROL_BLOCK_*` flags and no others.
    pub fn block(&mut self, module: HINSTANCE, flags: u32) {
        if flags != 0 && self.targets.is_none() {
            self.targets = Some(hook(module));
        }
        BLOCKED.store(flags, Ordering::Relaxed);
    }

    /// Take the hooks out again, before the module goes away.
    pub fn stop(&mut self) {
        BLOCKED.store(0, Ordering::Relaxed);
        for target in self.targets.take().into_iter().flatten() {
            // SAFETY: a target this hooked.
            let _ = unsafe { MH_DisableHook(target as *mut c_void) };
        }
        let end = Instant::now() + Duration::from_millis(200);
        while INSIDE.load(Ordering::Acquire) != 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn hook(module: HINSTANCE) -> Vec<usize> {
    let mut hooked = Vec::new();
    let mut add = |target: *mut c_void, detour: *mut c_void, original: &Original| {
        let mut before = null_mut();
        // SAFETY: the detours have the signatures of what they stand in for.
        unsafe {
            if MH_CreateHook(target, detour, &mut before) == MH_STATUS::MH_OK {
                original.0.store(before, Ordering::Release);
                if MH_EnableHook(target) == MH_STATUS::MH_OK {
                    hooked.push(target as usize);
                }
            }
        }
    };
    let pads: [PadState; 6] = [
        pad_state::<0>,
        pad_state::<1>,
        pad_state::<2>,
        pad_state::<3>,
        pad_state::<4>,
        pad_state::<5>,
    ];
    for ((target, detour), original) in pad_functions().into_iter().zip(pads).zip(&PADS) {
        add(target, detour as _, original);
    }
    // SAFETY: plain lookups in a module every game with a window has.
    unsafe {
        if let Ok(user) = GetModuleHandleW(w!("user32.dll")) {
            let asked: KeyState = key_state::<0>;
            let queued: KeyState = key_state::<1>;
            let all: KeyboardState = keyboard_state;
            for (name, detour, original) in [
                (s!("GetAsyncKeyState"), asked as *mut c_void, &KEYS[0]),
                (s!("GetKeyState"), queued as *mut c_void, &KEYS[1]),
                (s!("GetKeyboardState"), all as *mut c_void, &KEYBOARD),
            ]
            .into_iter()
            .chain(crate::pointer::detours())
            {
                if let Some(target) = GetProcAddress(user, name) {
                    add(target as *mut c_void, detour, original);
                }
            }
        }
    }
    let states: [DeviceState; 4] = [
        device_state::<0>,
        device_state::<1>,
        device_state::<2>,
        device_state::<3>,
    ];
    let data: [DeviceData; 4] = [
        device_data::<0>,
        device_data::<1>,
        device_data::<2>,
        device_data::<3>,
    ];
    for (at, [state, queue]) in device_methods(module).into_iter().enumerate().take(4) {
        add(state, states[at] as _, &STATES[at]);
        add(queue, data[at] as _, &DATA[at]);
    }
    hooked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocking_the_keyboard_leaves_the_mouse_buttons() {
        let mut keys = [0x80; 256];
        hide_keys(&mut keys, |flag| flag == p::CONTROL_BLOCK_KEYBOARD);
        let held: Vec<_> = (0..256).filter(|&key| keys[key] != 0).collect();
        assert_eq!(held, [1, 2, 4, 5, 6]);
    }
}
