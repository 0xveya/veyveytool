//! Kernel-level keyboard input for agents. Games under Wine/Proton ignore
//! synthetic Wayland keys (`wtype`) and computer-use key events, but accept a
//! real (virtual) keyboard: a uinput device on Linux, scancode `SendInput` on
//! Windows. Mouse clicks from computer-use tools already work, so only keys
//! live here.
use anyhow::{Context, Result, ensure};
use std::time::Duration;

/// (name, PC set-1 scancode, extended). Linux key codes equal the set-1
/// scancodes for the main block; arrows are mapped separately.
const KEYS: &[(&str, u16, bool)] = &[
    ("esc", 0x01, false),
    ("escape", 0x01, false),
    ("1", 0x02, false),
    ("2", 0x03, false),
    ("3", 0x04, false),
    ("4", 0x05, false),
    ("5", 0x06, false),
    ("6", 0x07, false),
    ("7", 0x08, false),
    ("8", 0x09, false),
    ("9", 0x0A, false),
    ("0", 0x0B, false),
    ("backspace", 0x0E, false),
    ("tab", 0x0F, false),
    ("q", 0x10, false),
    ("w", 0x11, false),
    ("e", 0x12, false),
    ("r", 0x13, false),
    ("t", 0x14, false),
    ("y", 0x15, false),
    ("u", 0x16, false),
    ("i", 0x17, false),
    ("o", 0x18, false),
    ("p", 0x19, false),
    ("enter", 0x1C, false),
    ("return", 0x1C, false),
    ("ctrl", 0x1D, false),
    ("a", 0x1E, false),
    ("s", 0x1F, false),
    ("d", 0x20, false),
    ("f", 0x21, false),
    ("g", 0x22, false),
    ("h", 0x23, false),
    ("j", 0x24, false),
    ("k", 0x25, false),
    ("l", 0x26, false),
    ("shift", 0x2A, false),
    ("z", 0x2C, false),
    ("x", 0x2D, false),
    ("c", 0x2E, false),
    ("v", 0x2F, false),
    ("b", 0x30, false),
    ("n", 0x31, false),
    ("m", 0x32, false),
    ("alt", 0x38, false),
    ("space", 0x39, false),
    ("f1", 0x3B, false),
    ("f2", 0x3C, false),
    ("f3", 0x3D, false),
    ("f4", 0x3E, false),
    ("f5", 0x3F, false),
    ("f6", 0x40, false),
    ("f7", 0x41, false),
    ("f8", 0x42, false),
    ("f9", 0x43, false),
    ("f10", 0x44, false),
    ("f11", 0x57, false),
    ("f12", 0x58, false),
    ("up", 0x48, true),
    ("left", 0x4B, true),
    ("right", 0x4D, true),
    ("down", 0x50, true),
];

/// One step: keys held together (e.g. `shift+w`) for a duration.
#[derive(Clone, Debug, PartialEq)]
pub struct Press {
    pub keys: Vec<&'static (&'static str, u16, bool)>,
    pub hold: Duration,
}

/// Parse `w 2 shift+w 1.5 e` into presses (default hold 0.12 s).
pub fn parse(words: &[String]) -> Result<Vec<Press>> {
    let mut presses = Vec::new();
    let mut iter = words.iter().peekable();
    while let Some(word) = iter.next() {
        let keys = word
            .split('+')
            .map(|name| {
                let lower = name.to_lowercase();
                KEYS.iter()
                    .find(|(k, ..)| *k == lower)
                    .with_context(|| format!("Unknown key {name:?}"))
            })
            .collect::<Result<Vec<_>>>()?;
        let hold = match iter.peek().and_then(|s| s.parse::<f64>().ok()) {
            Some(seconds) => {
                iter.next();
                seconds
            }
            None => 0.12,
        };
        ensure!(
            (0.0..=30.0).contains(&hold),
            "Hold keys for at most 30 seconds"
        );
        presses.push(Press {
            keys,
            hold: Duration::from_secs_f64(hold),
        });
    }
    ensure!(!presses.is_empty(), "Name at least one key, e.g. w 2");
    Ok(presses)
}

#[cfg(target_os = "linux")]
fn linux_code(scancode: u16, extended: bool) -> u16 {
    match (scancode, extended) {
        (0x48, true) => 103,
        (0x4B, true) => 105,
        (0x4D, true) => 106,
        (0x50, true) => 108,
        (code, _) => code,
    }
}

/// Runs `release` when dropped unless `done` was called, so a key or
/// button pressed down is let go even when something fails or panics before
/// the normal release.
struct Release<F: FnMut()> {
    release: Option<F>,
}

impl<F: FnMut()> Release<F> {
    fn new(release: F) -> Self {
        Self {
            release: Some(release),
        }
    }
    fn done(mut self) {
        self.release = None;
    }
}

impl<F: FnMut()> Drop for Release<F> {
    fn drop(&mut self) {
        if let Some(release) = &mut self.release {
            release();
        }
    }
}

#[cfg(target_os = "linux")]
mod keyboard {
    use super::*;
    use evdev::{AttributeSet, KeyCode, uinput::VirtualDevice};
    use std::sync::{Mutex, OnceLock};

    static DEVICE: OnceLock<Mutex<VirtualDevice>> = OnceLock::new();

    /// The process's virtual keyboard, created once (the compositor needs a
    /// moment to pick up a new keyboard, so only the first use waits).
    pub(super) fn device() -> Result<&'static Mutex<VirtualDevice>> {
        if let Some(device) = DEVICE.get() {
            return Ok(device);
        }
        let mut keys = AttributeSet::<KeyCode>::new();
        for (_, scancode, extended) in KEYS {
            keys.insert(KeyCode::new(linux_code(*scancode, *extended)));
        }
        let device = VirtualDevice::builder()
            .context("Open /dev/uinput (join the uinput or input group)")?
            .name("veyveytool agent keyboard")
            .with_keys(&keys)?
            .build()?;
        std::thread::sleep(Duration::from_millis(600));
        Ok(DEVICE.get_or_init(|| Mutex::new(device)))
    }
}

/// Create the virtual keyboard now (Linux), so the first real key press
/// doesn't wait for the compositor. Other platforms need nothing.
pub fn prepare_keyboard() -> Result<()> {
    #[cfg(target_os = "linux")]
    keyboard::device()?;
    Ok(())
}

/// Press each step in order on the virtual keyboard (Linux) or with
/// `SendInput` (Windows). Keys pressed down are always released again.
pub fn send(presses: &[Press]) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        use evdev::{EventType, InputEvent};
        let device = keyboard::device()?;
        let mut device = device
            .lock()
            .map_err(|_| anyhow::anyhow!("keyboard lock poisoned"))?;
        for press in presses {
            let event = |value| {
                press
                    .keys
                    .iter()
                    .map(|(_, s, e)| InputEvent::new(EventType::KEY.0, linux_code(*s, *e), value))
                    .collect::<Vec<_>>()
            };
            device.emit(&event(1))?;
            let device = &mut *device;
            let release = Release::new(|| {
                let _ = device.emit(&event(0));
            });
            std::thread::sleep(press.hold);
            release.done();
            device.emit(&event(0))?;
            std::thread::sleep(Duration::from_millis(80));
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
            KEYEVENTF_SCANCODE, SendInput,
        };
        let send = |press: &Press, up: bool| {
            let inputs: Vec<INPUT> = press
                .keys
                .iter()
                .map(|(_, scancode, extended)| INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: 0,
                            wScan: *scancode,
                            dwFlags: KEYEVENTF_SCANCODE
                                | if *extended { KEYEVENTF_EXTENDEDKEY } else { 0 }
                                | if up { KEYEVENTF_KEYUP } else { 0 },
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                })
                .collect();
            // SAFETY: `inputs` is a valid array of INPUT structures.
            let sent = unsafe {
                SendInput(
                    inputs.len() as u32,
                    inputs.as_ptr(),
                    std::mem::size_of::<INPUT>() as i32,
                )
            };
            sent as usize == inputs.len()
        };
        for press in presses {
            // The key-up goes out even when the key-down was (partly) blocked.
            let release = Release::new(|| {
                send(press, true);
            });
            if !send(press, false) {
                drop(release);
                anyhow::bail!(
                    "Windows blocked the key press (a game running as administrator only \
                     accepts input from programs that also run as administrator)"
                );
            }
            std::thread::sleep(press.hold);
            release.done();
            anyhow::ensure!(send(press, true), "Windows blocked the key release");
            std::thread::sleep(Duration::from_millis(80));
        }
        Ok(())
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = presses;
        anyhow::bail!("Keyboard input is supported on Linux and Windows")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_runs_unless_done() {
        let released = std::cell::Cell::new(0);
        drop(Release::new(|| released.set(released.get() + 1)));
        assert_eq!(released.get(), 1, "dropped early: released");
        Release::new(|| released.set(released.get() + 1)).done();
        assert_eq!(released.get(), 1, "normal path releases itself");
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _held = Release::new(|| released.set(released.get() + 1));
            panic!("interrupted while holding");
        }));
        assert!(caught.is_err());
        assert_eq!(released.get(), 2, "released while unwinding");
    }

    #[test]
    fn key_steps_parse_holds_and_chords() {
        let words: Vec<String> = ["w", "2", "shift+w", "1.5", "e"].map(String::from).to_vec();
        let presses = parse(&words).unwrap();
        assert_eq!(presses.len(), 3);
        assert_eq!(presses[0].hold, Duration::from_secs(2));
        assert_eq!(presses[1].keys.len(), 2);
        assert_eq!(presses[2].hold, Duration::from_millis(120));
        assert!(parse(&["nope".to_string()]).is_err());
    }
}

/// Buttons and stick directions of the virtual gamepad (Xbox 360 layout).
const PAD: &[&str] = &[
    "a", "b", "x", "y", "lb", "rb", "lt", "rt", "back", "start", "guide", "ls", "rs", "up", "down",
    "left", "right", "ls-up", "ls-down", "ls-left", "ls-right", "rs-up", "rs-down", "rs-left",
    "rs-right",
];

/// One gamepad step: buttons/directions held together for a duration.
#[derive(Clone, Debug, PartialEq)]
pub struct PadPress {
    pub buttons: Vec<&'static str>,
    pub hold: Duration,
}

/// Parse `rs 0.1 ls-up 2 a` into gamepad presses (default hold 0.12 s).
pub fn parse_pad(words: &[String]) -> Result<Vec<PadPress>> {
    let mut out = Vec::new();
    let mut iter = words.iter().peekable();
    while let Some(word) = iter.next() {
        let buttons =
            word.split('+')
                .map(|b| {
                    let lower = b.to_lowercase();
                    PAD.iter().find(|p| **p == lower).copied().with_context(|| {
                        format!("Unknown pad button {b:?} (one of {})", PAD.join(" "))
                    })
                })
                .collect::<Result<Vec<_>>>()?;
        let hold = match iter.peek().and_then(|s| s.parse::<f64>().ok()) {
            Some(s) => {
                iter.next();
                s
            }
            None => 0.12,
        };
        ensure!((0.0..=30.0).contains(&hold), "Hold for at most 30 seconds");
        out.push(PadPress {
            buttons,
            hold: Duration::from_secs_f64(hold),
        });
    }
    ensure!(!out.is_empty(), "Name at least one pad button, e.g. rs");
    Ok(out)
}

/// A virtual gamepad with the Xbox 360 button layout (uinput). Wine/Proton and Steam read it
/// straight from `/dev/input`, so it reaches the game even where the
/// compositor ignores virtual keyboards (headless agent desktops) and
/// without focusing the game. It stays plugged in for the process lifetime.
#[cfg(target_os = "linux")]
mod pad {
    use super::*;
    use evdev::{
        AbsInfo, AbsoluteAxisCode, AttributeSet, BusType, EventType, InputEvent, InputId, KeyCode,
        UinputAbsSetup, uinput::VirtualDevice,
    };
    use std::sync::{Mutex, OnceLock};

    static DEVICE: OnceLock<Mutex<VirtualDevice>> = OnceLock::new();

    fn device() -> Result<&'static Mutex<VirtualDevice>> {
        if let Some(d) = DEVICE.get() {
            return Ok(d);
        }
        let mut keys = AttributeSet::<KeyCode>::new();
        for k in [
            KeyCode::BTN_SOUTH,
            KeyCode::BTN_EAST,
            KeyCode::BTN_NORTH,
            KeyCode::BTN_WEST,
            KeyCode::BTN_TL,
            KeyCode::BTN_TR,
            KeyCode::BTN_SELECT,
            KeyCode::BTN_START,
            KeyCode::BTN_MODE,
            KeyCode::BTN_THUMBL,
            KeyCode::BTN_THUMBR,
        ] {
            keys.insert(k);
        }
        let stick = AbsInfo::new(0, -32768, 32767, 16, 128, 0);
        let trigger = AbsInfo::new(0, 0, 255, 0, 0, 0);
        let hat = AbsInfo::new(0, -1, 1, 0, 0, 0);
        let mut builder = VirtualDevice::builder()
            .context("Open /dev/uinput (join the uinput or input group)")?
            // A neutral open-source id (pid.codes): Steam Input leaves it to
            // the game (it only forwards to focused windows), while SDL/Wine
            // map its standard evdev gamepad layout like an Xbox pad.
            .name("veyveytool virtual gamepad")
            .input_id(InputId::new(BusType::BUS_USB, 0x1209, 0x5656, 0x0100))
            .with_keys(&keys)?;
        for (code, info) in [
            (AbsoluteAxisCode::ABS_X, stick),
            (AbsoluteAxisCode::ABS_Y, stick),
            (AbsoluteAxisCode::ABS_RX, stick),
            (AbsoluteAxisCode::ABS_RY, stick),
            (AbsoluteAxisCode::ABS_Z, trigger),
            (AbsoluteAxisCode::ABS_RZ, trigger),
            (AbsoluteAxisCode::ABS_HAT0X, hat),
            (AbsoluteAxisCode::ABS_HAT0Y, hat),
        ] {
            builder = builder.with_absolute_axis(&UinputAbsSetup::new(code, info))?;
        }
        let device = builder.build()?;
        // Give Wine/SDL time to notice the hot-plugged controller.
        std::thread::sleep(Duration::from_millis(4000));
        Ok(DEVICE.get_or_init(|| Mutex::new(device)))
    }

    fn events(button: &str, down: bool) -> Vec<InputEvent> {
        let key = |code: KeyCode| InputEvent::new(EventType::KEY.0, code.0, down as i32);
        let abs = |code: AbsoluteAxisCode, v: i32| {
            InputEvent::new(EventType::ABSOLUTE.0, code.0, if down { v } else { 0 })
        };
        vec![match button {
            "a" => key(KeyCode::BTN_SOUTH),
            "b" => key(KeyCode::BTN_EAST),
            "x" => key(KeyCode::BTN_NORTH),
            "y" => key(KeyCode::BTN_WEST),
            "lb" => key(KeyCode::BTN_TL),
            "rb" => key(KeyCode::BTN_TR),
            "back" => key(KeyCode::BTN_SELECT),
            "start" => key(KeyCode::BTN_START),
            "guide" => key(KeyCode::BTN_MODE),
            "ls" => key(KeyCode::BTN_THUMBL),
            "rs" => key(KeyCode::BTN_THUMBR),
            "lt" => abs(AbsoluteAxisCode::ABS_Z, 255),
            "rt" => abs(AbsoluteAxisCode::ABS_RZ, 255),
            "up" => abs(AbsoluteAxisCode::ABS_HAT0Y, -1),
            "down" => abs(AbsoluteAxisCode::ABS_HAT0Y, 1),
            "left" => abs(AbsoluteAxisCode::ABS_HAT0X, -1),
            "right" => abs(AbsoluteAxisCode::ABS_HAT0X, 1),
            "ls-up" => abs(AbsoluteAxisCode::ABS_Y, -32767),
            "ls-down" => abs(AbsoluteAxisCode::ABS_Y, 32767),
            "ls-left" => abs(AbsoluteAxisCode::ABS_X, -32767),
            "ls-right" => abs(AbsoluteAxisCode::ABS_X, 32767),
            "rs-up" => abs(AbsoluteAxisCode::ABS_RY, -32767),
            "rs-down" => abs(AbsoluteAxisCode::ABS_RY, 32767),
            "rs-left" => abs(AbsoluteAxisCode::ABS_RX, -32767),
            _ => abs(AbsoluteAxisCode::ABS_RX, 32767),
        }]
    }

    /// Create the virtual gamepad now (it takes about 4 s before games see
    /// it), so a later press doesn't wait.
    pub fn prepare() -> Result<()> {
        device().map(|_| ())
    }

    pub fn send(presses: &[PadPress]) -> Result<()> {
        let device = device()?;
        let mut device = device
            .lock()
            .map_err(|_| anyhow::anyhow!("gamepad lock poisoned"))?;
        for press in presses {
            let down: Vec<InputEvent> =
                press.buttons.iter().flat_map(|b| events(b, true)).collect();
            let up: Vec<InputEvent> = press
                .buttons
                .iter()
                .flat_map(|b| events(b, false))
                .collect();
            device.emit(&down)?;
            let device = &mut *device;
            // Buttons are let go even if the hold is interrupted.
            let release = super::Release::new(|| {
                let _ = device.emit(&up);
            });
            std::thread::sleep(press.hold);
            release.done();
            device.emit(&up)?;
            std::thread::sleep(Duration::from_millis(80));
        }
        Ok(())
    }
}

/// Create the virtual gamepad in advance (Linux), so the first press does
/// not wait the ~4 s games need to notice a new controller.
pub fn prepare_pad() -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        pad::prepare()
    }
    #[cfg(not(target_os = "linux"))]
    {
        anyhow::bail!("The virtual gamepad is Linux-only")
    }
}

/// Press buttons on the virtual gamepad (Linux only; Windows needs a
/// driver such as ViGEm, so use keys there).
pub fn send_pad(presses: &[PadPress]) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        pad::send(presses)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = presses;
        anyhow::bail!("The virtual gamepad is Linux-only; use keyboard input on this platform")
    }
}
