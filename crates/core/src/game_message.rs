//! A line of text in the game's own picture, for hotkeys. No window has to
//! come up over the game for it: Dark Souls III could freeze when one did.
use crate::game_overlay::{KEEPALIVE, Layer, lock, shared};
use std::{
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use veyveytool_games::Game;
use veyveytool_overlay_host::overlay::Frame;
use veyveytool_panel::draw;

/// How long a line stays that only confirms something.
pub const SHORT: Duration = Duration::from_millis(2200);
/// How long one stays that wasn't expected.
pub const LONG: Duration = Duration::from_secs(5);
/// How long it lights up, so that the same text twice is seen twice.
const LIT: Duration = Duration::from_millis(450);
const LIT_STEP: Duration = Duration::from_millis(30);

#[derive(Clone)]
struct Message {
    game: Game,
    text: String,
    is_error: bool,
    colors: draw::Colors,
    since: Instant,
    shown: Duration,
}

/// The message that is shown, by a thread that ends with it.
fn current() -> MutexGuard<'static, Option<Message>> {
    static CURRENT: Mutex<Option<Message>> = Mutex::new(None);
    CURRENT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Shows it in the game, instead of what was there. `false` if the player
/// looks at something else or nothing of ours draws in the game yet.
pub fn show(game: Game, text: &str, is_error: bool, colors: draw::Colors, shown: Duration) -> bool {
    if !lock(&shared(game)).is_in_front() {
        return false;
    }
    let message = Message {
        game,
        text: text.to_owned(),
        is_error,
        colors,
        since: Instant::now(),
        shown,
    };
    let is_running = current().replace(message).is_some();
    if is_running {
        return true;
    }
    let started = std::thread::Builder::new()
        .name("veyveytool-message".into())
        .spawn(run);
    if started.is_err() {
        *current() = None;
    }
    started.is_ok()
}

fn run() {
    let mut last = None;
    loop {
        let message = {
            let mut current = current();
            current.take_if(|message| message.since.elapsed() >= message.shown);
            current.clone()
        };
        let game = message.as_ref().map(|message| message.game);
        if let Some(last) = last.filter(|last| Some(*last) != game) {
            lock(&shared(last)).release(Layer::Message);
        }
        let Some(message) = message else {
            return;
        };
        last = game;
        draw(&message);
        std::thread::sleep(if message.since.elapsed() < LIT {
            LIT_STEP
        } else {
            KEEPALIVE
        });
    }
}

fn draw(message: &Message) {
    let overlay = shared(message.game);
    let mut overlay = lock(&overlay);
    let Some(display) = overlay.display() else {
        return;
    };
    let at = message.since.elapsed().as_secs_f32() / LIT.as_secs_f32();
    let mut frame = Frame::new();
    draw::message(
        &mut frame,
        display,
        &message.text,
        message.is_error,
        &message.colors,
        1. - at.min(1.),
    );
    overlay.show(Layer::Message, Some(frame));
}
