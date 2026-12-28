//! Exercise the real low-level hook on an isolated Windows runner.
use crate::Rules;
use std::{ptr::null_mut, time::Duration};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, RegisterHotKey, SendInput,
    UnregisterHotKey, VK_CONTROL, VK_END, VK_F20, VK_F21, VK_F22, VK_F23, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{MSG, PM_REMOVE, PeekMessageW, WM_HOTKEY};

fn send(keys: &[(u16, bool)]) {
    send_scanned(keys, 0);
}

fn send_scanned(keys: &[(u16, bool)], scan: u16) {
    let events: Vec<_> = keys
        .iter()
        .map(|&(w_vk, down)| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: w_vk,
                    wScan: scan,
                    dwFlags: if down { 0 } else { KEYEVENTF_KEYUP },
                    ..Default::default()
                },
            },
        })
        .collect();
    let count = events.len() as u32;
    // SAFETY: the slice contains count initialized keyboard inputs for the duration of the call.
    let sent = unsafe { SendInput(count, events.as_ptr(), size_of::<INPUT>() as i32) };
    assert_eq!(sent, count, "{}", std::io::Error::last_os_error());
}

#[test]
fn global_shortcuts_survive_rebinding_and_swallow_repeats() {
    // Never send keys to a developer's desktop during ordinary test runs.
    if std::env::var_os("GITHUB_ACTIONS").is_none()
        && std::env::var_os("VEYVEYTOOL_TEST_INPUT").is_none()
    {
        return;
    }
    let bindings = [
        "Num1",
        "Num2",
        "NumAdd",
        "NumSubtract",
        "Ctrl+Shift+F20",
        "F21",
        "F22",
        "F22",
        "F23",
    ]
    .map(String::from);
    let (old, _) = crate::listen(&bindings, Rules::default()).unwrap();
    let (_listener, fired) = crate::listen(&bindings, Rules::default()).unwrap();
    drop(old);
    // A competing RegisterHotKey doesn't own a low-level hook's key.
    // SAFETY: a null handle associates the registration with this thread.
    let registered = unsafe { RegisterHotKey(null_mut(), 17, 0, VK_F23.into()) };
    assert_ne!(registered, 0);
    assert!(super::is_registered(VK_F23.into(), 0));
    assert!(!super::is_registered(VK_F23.into(), super::CTRL));
    for key in [0x61, 0x62, 0x6B, 0x6D] {
        send(&[(key, true), (key, true), (key, false)]);
    }
    for (a, b) in [(VK_CONTROL, VK_SHIFT), (VK_SHIFT, VK_CONTROL)] {
        send(&[
            (a, true),
            (b, true),
            (VK_F20, true),
            (a, false),
            (VK_F20, true),
            (b, false),
            (VK_F20, false),
        ]);
    }
    for key in [VK_F21, VK_F22, VK_F23] {
        send(&[(key, true), (key, false)]);
    }
    // The keypad's 1 without Num Lock, then the other End.
    send_scanned(&[(VK_END, true), (VK_END, false)], 0x4F);
    send(&[(VK_END, true), (VK_END, false)]);
    for index in [0, 1, 2, 3, 4, 4, 5, 6, 8, 0] {
        assert_eq!(fired.recv_timeout(Duration::from_secs(3)).unwrap(), index);
    }
    assert!(fired.recv_timeout(Duration::from_millis(100)).is_err());

    // Whoever registered the key only gets it when it's shared.
    assert!(!was_told());
    let one = ["F23".to_owned()];
    let press = || send(&[(VK_F23, true), (VK_F23, true), (VK_F23, false)]);
    let share = Rules {
        share: true,
        ..Rules::default()
    };
    let (_listener, fired) = crate::listen(&one, share).unwrap();
    press();
    assert_eq!(fired.recv_timeout(Duration::from_secs(3)).unwrap(), 0);
    assert!(fired.recv_timeout(Duration::from_millis(100)).is_err());
    assert!(was_told());

    // Another program has the focus than the game.
    let only_in_game = Rules {
        only_in_game: true,
        ..Rules::default()
    };
    let (_listener, fired) = crate::listen(&one, only_in_game).unwrap();
    crate::set_game(Some(u32::MAX));
    press();
    assert!(fired.recv_timeout(Duration::from_millis(300)).is_err());
    assert!(was_told());
    // The game was closed.
    crate::set_game(None);
    press();
    assert_eq!(fired.recv_timeout(Duration::from_secs(3)).unwrap(), 0);
    assert!(!was_told());
    // SAFETY: same thread and identifier as the registration above.
    unsafe { UnregisterHotKey(null_mut(), 17) };
}

/// Whether Windows told this thread about its registered key.
fn was_told() -> bool {
    std::thread::sleep(Duration::from_millis(100));
    let mut told = false;
    // SAFETY: all zeros is a valid `MSG`, and it's written for this thread only.
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        while PeekMessageW(&mut message, null_mut(), WM_HOTKEY, WM_HOTKEY, PM_REMOVE) != 0 {
            told = true;
        }
    }
    told
}
