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

/// Press each step in order on a fresh virtual keyboard.
pub fn send(presses: &[Press]) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        use evdev::{AttributeSet, EventType, InputEvent, KeyCode, uinput::VirtualDevice};
        let mut keys = AttributeSet::<KeyCode>::new();
        for (_, scancode, extended) in KEYS {
            keys.insert(KeyCode::new(linux_code(*scancode, *extended)));
        }
        let mut device = VirtualDevice::builder()
            .context("Open /dev/uinput (join the uinput or input group)")?
            .name("veyveytool agent keyboard")
            .with_keys(&keys)?
            .build()?;
        // Give the compositor time to pick up the new keyboard.
        std::thread::sleep(Duration::from_millis(600));
        for press in presses {
            let event = |value| {
                press
                    .keys
                    .iter()
                    .map(|(_, s, e)| InputEvent::new(EventType::KEY.0, linux_code(*s, *e), value))
                    .collect::<Vec<_>>()
            };
            device.emit(&event(1))?;
            std::thread::sleep(press.hold);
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
            unsafe {
                SendInput(
                    inputs.len() as u32,
                    inputs.as_ptr(),
                    std::mem::size_of::<INPUT>() as i32,
                )
            }
        };
        for press in presses {
            send(press, false);
            std::thread::sleep(press.hold);
            send(press, true);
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
