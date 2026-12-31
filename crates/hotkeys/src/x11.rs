//! Keys that are pressed alone, on Linux. No desktop binds a lone Shift, so
//! the X server that games run in is asked for them. It hears of keys only
//! while one of its windows has the focus, and nothing is kept from it.
use crate::{GAME, combination, is_alone};
use anyhow::{Context, Result};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{Receiver, Sender, channel},
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        res::{self, ConnectionExt as _},
        xinput::{self, ConnectionExt as _},
        xproto::{
            AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask,
            WindowClass,
        },
    },
    rust_connection::RustConnection,
};

/// The keysym of each key in [`crate::ALONE`].
const KEYSYMS: [(&str, u32); 2] = [("RShift", 0xffe2), ("RCtrl", 0xffe4)];

/// Keeps [`listen`] going until it's dropped.
pub struct Listener {
    connection: Arc<RustConnection>,
    is_over: Arc<AtomicBool>,
    window: u32,
}

impl Listener {
    /// Whether nothing is heard any more, as when the X server is gone.
    pub fn is_over(&self) -> bool {
        self.is_over.load(Ordering::Relaxed)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Relaxed);
        // Something to wake the thread up with.
        let wake = ClientMessageEvent::new(32, self.window, AtomEnum::STRING, [0u32; 5]);
        let _ = (self.connection).send_event(false, self.window, EventMask::NO_EVENT, wake);
        let _ = self.connection.flush();
    }
}

/// Listen for the combinations that are one key pressed alone and send the
/// index of each, while the game of [`crate::set_game`] has the focus. The
/// others belong to the desktop.
pub fn listen(combos: &[String]) -> Result<(Listener, Receiver<usize>)> {
    let mut keys = Vec::new();
    for (index, combo) in combos.iter().enumerate() {
        let combo = combination(combo)?.filter(|combo| is_alone(combo));
        let keysym = KEYSYMS
            .iter()
            .find(|(name, _)| combo.as_deref() == Some(name));
        keys.extend(keysym.map(|(_, keysym)| (*keysym, index)));
    }
    let (connection, screen) = x11rb::connect(None).context("Connect to the X server")?;
    let screen = &connection.setup().roots[screen];
    let (root, visual) = (screen.root, screen.root_visual);
    connection.xinput_xi_query_version(2, 2)?.reply()?;
    let mask = xinput::EventMask {
        deviceid: xinput::Device::ALL_MASTER.into(),
        mask: vec![xinput::XIEventMask::RAW_KEY_PRESS | xinput::XIEventMask::RAW_KEY_RELEASE],
    };
    connection.xinput_xi_select_events(root, &[mask])?.check()?;
    let window = connection.generate_id()?;
    let class = WindowClass::INPUT_ONLY;
    let none = CreateWindowAux::new();
    connection
        .create_window(0, window, root, 0, 0, 1, 1, 0, class, visual, &none)?
        .check()?;
    let connection = Arc::new(connection);
    let is_over = Arc::new(AtomicBool::new(false));
    let (send, receive) = channel();
    let theirs = (connection.clone(), is_over.clone());
    std::thread::Builder::new()
        .name("veyveytool-keys".into())
        .spawn(move || {
            if let Err(error) = follow(&theirs.0, &theirs.1, &keys, &send) {
                eprintln!("Keys pressed alone aren't heard any more: {error:#}");
            }
            theirs.1.store(true, Ordering::Relaxed);
        })?;
    let listener = Listener {
        connection,
        is_over,
        window,
    };
    Ok((listener, receive))
}

fn follow(
    connection: &RustConnection,
    is_over: &AtomicBool,
    keys: &[(u32, usize)],
    fired: &Sender<usize>,
) -> Result<()> {
    let mut held = Vec::new();
    loop {
        let event = connection.wait_for_event()?;
        if is_over.load(Ordering::Relaxed) {
            return Ok(());
        }
        let code = match event {
            Event::XinputRawKeyRelease(event) => {
                held.retain(|code| *code != event.detail);
                continue;
            }
            Event::XinputRawKeyPress(event) if !held.contains(&event.detail) => event.detail,
            _ => continue,
        };
        held.push(code);
        // Asked every time, as the layout changes with the keyboard.
        let Ok(keycode) = u8::try_from(code) else {
            continue;
        };
        let symbols = connection
            .get_keyboard_mapping(keycode, 1)?
            .reply()?
            .keysyms;
        let key = keys.iter().find(|(keysym, _)| symbols.contains(keysym));
        if let Some((_, index)) = key
            && is_game_in_front(connection)
            && fired.send(*index).is_err()
        {
            return Ok(());
        }
    }
}

/// Whether the window with the focus belongs to the attached game.
fn is_game_in_front(connection: &RustConnection) -> bool {
    let game = GAME.load(Ordering::Relaxed);
    game != 0 && focused(connection).is_ok_and(|pid| pid == Some(game))
}

/// The process of the window with the focus. The server knows it even if the
/// game runs in a container that numbers its processes itself.
fn focused(connection: &RustConnection) -> Result<Option<u32>> {
    let client = connection.get_input_focus()?.reply()?.focus;
    let mask = res::ClientIdMask::LOCAL_CLIENT_PID;
    let ask = res::ClientIdSpec { client, mask };
    let answer = connection.res_query_client_ids(&[ask])?.reply()?;
    let pid = answer.ids.iter().find(|id| id.spec.mask == mask);
    Ok(pid.and_then(|id| id.value.first().copied()))
}
