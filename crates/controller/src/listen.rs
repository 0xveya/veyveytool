//! Reading real controllers with gilrs on a background thread.
use super::*;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    time::Instant,
};

/// What the listener reports.
#[derive(Debug)]
pub enum Signal<Id> {
    /// A binding was recognized.
    Fired(Id),
    /// A raw button event (for recording a new binding).
    Event(Event),
    /// A controller is gone, with whatever was held on it.
    Disconnected(DeviceId),
    /// Controllers can't be read; the listener stopped.
    Failed(String),
}

/// Reads controllers until dropped. Dropping doesn't wait: the thread sees
/// the stop flag within [`POLL`] (or exits as soon as nobody receives).
pub struct Listener {
    stop: Arc<AtomicBool>,
    epoch: Instant,
}

impl Listener {
    /// The listener's clock, in the same units as [`Event::at`].
    pub fn now(&self) -> Duration {
        self.epoch.elapsed()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Longest the thread blocks before checking whether it should stop.
const POLL: Duration = Duration::from_millis(100);

/// Start reading every connected (and later connected) controller, sending
/// recognized `bindings` and raw events to `send`.
pub fn listen<Id: Clone + Send + 'static>(
    bindings: Vec<(Id, Gesture)>,
    timing: Timing,
    send: Sender<Signal<Id>>,
) -> Result<Listener, Invalid> {
    let recognizer = Recognizer::new(bindings, timing)?;
    let stop = Arc::new(AtomicBool::new(false));
    let epoch = Instant::now();
    let failed = send.clone();
    let started = std::thread::Builder::new()
        .name("veyveytool-controller".into())
        .spawn({
            let stop = stop.clone();
            move || {
                let mut gilrs = match gilrs::GilrsBuilder::new().build() {
                    Ok(gilrs) => gilrs,
                    Err(error) => {
                        let _ = send.send(Signal::Failed(format!("Read controllers: {error}")));
                        return;
                    }
                };
                let mut reader = Reader {
                    recognizer,
                    sources: Vec::new(),
                    send,
                };
                while !stop.load(Ordering::Relaxed) {
                    let wait = reader
                        .recognizer
                        .next_deadline()
                        .map_or(POLL, |d| d.saturating_sub(epoch.elapsed()).min(POLL));
                    let event = gilrs.next_event_blocking(Some(wait));
                    let event = event.map(|event| (event.id, Input::of(event.event)));
                    let source = |id| {
                        let pad = gilrs.gamepad(id);
                        source_of(pad.name(), pad.vendor_id())
                    };
                    if reader.step(event, epoch.elapsed(), source).is_err() {
                        return;
                    }
                }
            }
        });
    if let Err(error) = started {
        let _ = failed.send(Signal::Failed(format!("Read controllers: {error}")));
    }
    Ok(Listener { stop, epoch })
}

/// What an event means for the bindings.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Input {
    Button(Button, bool),
    Gone,
    /// Sticks, and buttons without a name.
    Other,
}

impl Input {
    fn of(event: gilrs::EventType) -> Self {
        use gilrs::EventType::{ButtonPressed, ButtonReleased, Disconnected};
        let (button, pressed) = match event {
            ButtonPressed(button, _) => (button, true),
            ButtonReleased(button, _) => (button, false),
            Disconnected => return Self::Gone,
            _ => return Self::Other,
        };
        map(button).map_or(Self::Other, |button| Self::Button(button, pressed))
    }
}

/// Nobody receives signals any more.
#[derive(Debug)]
pub(crate) struct Closed;

/// What the listener's thread does with the events it gets. `Pad` is how
/// gilrs tells controllers apart.
pub(crate) struct Reader<Id, Pad> {
    pub recognizer: Recognizer<Id>,
    pub sources: Vec<(Pad, Source)>,
    pub send: Sender<Signal<Id>>,
}

impl<Id: Clone, Pad: Copy + PartialEq + Into<usize>> Reader<Id, Pad> {
    /// Takes one event, or none when nothing came in time. A moving stick
    /// sends events all the time, so what waits is due after any event.
    pub fn step(
        &mut self,
        event: Option<(Pad, Input)>,
        at: Duration,
        source: impl FnOnce(Pad) -> Source,
    ) -> Result<(), Closed> {
        match event {
            Some((pad, Input::Button(button, pressed))) => {
                self.button(pad, button, pressed, at, source)?;
            }
            Some((pad, Input::Gone)) => {
                self.sources.retain(|(id, _)| *id != pad);
                let device = DeviceId(pad.into() as u64);
                self.recognizer.disconnect(device);
                self.signal(Signal::Disconnected(device))?;
            }
            Some((_, Input::Other)) | None => {}
        }
        let due = self.recognizer.tick(at);
        self.fired(due)
    }

    fn button(
        &mut self,
        pad: Pad,
        button: Button,
        pressed: bool,
        at: Duration,
        source: impl FnOnce(Pad) -> Source,
    ) -> Result<(), Closed> {
        let known = self.sources.iter().find(|(id, _)| *id == pad);
        let source = match known {
            Some((_, source)) => *source,
            None => {
                let source = source(pad);
                self.sources.push((pad, source));
                source
            }
        };
        let event = Event {
            device: DeviceId(pad.into() as u64),
            source,
            button,
            pressed,
            at,
        };
        self.signal(Signal::Event(event))?;
        let ids = self.recognizer.event(event);
        self.fired(ids)
    }

    fn fired(&self, ids: Vec<Id>) -> Result<(), Closed> {
        ids.into_iter()
            .try_for_each(|id| self.signal(Signal::Fired(id)))
    }

    fn signal(&self, signal: Signal<Id>) -> Result<(), Closed> {
        self.send.send(signal).map_err(|_| Closed)
    }
}

/// Steam Input's virtual pads use Valve's vendor id; veyveytool's own
/// virtual pad (used by `veyveytool agent pad` and lock-on) names itself.
pub fn source_of(name: &str, vendor: Option<u16>) -> Source {
    let lower = name.to_ascii_lowercase();
    if lower.contains("veyveytool") {
        Source::Synthetic
    } else if vendor == Some(0x28de) || lower.contains("steam virtual") {
        Source::Virtual
    } else {
        Source::Physical
    }
}

fn map(button: gilrs::Button) -> Option<Button> {
    use gilrs::Button as G;
    Some(match button {
        G::South => Button::South,
        G::East => Button::East,
        G::West => Button::West,
        G::North => Button::North,
        G::LeftTrigger => Button::L1,
        G::RightTrigger => Button::R1,
        G::LeftTrigger2 => Button::L2,
        G::RightTrigger2 => Button::R2,
        G::LeftThumb => Button::L3,
        G::RightThumb => Button::R3,
        G::Select => Button::Select,
        G::Start => Button::Start,
        G::Mode => Button::Guide,
        G::DPadUp => Button::Up,
        G::DPadDown => Button::Down,
        G::DPadLeft => Button::Left,
        G::DPadRight => Button::Right,
        _ => return None,
    })
}

/// Instantaneous state of the most recently active controller.
#[derive(Default)]
pub struct PadState {
    pub buttons: Buttons,
    pub sticks: [[f32; 2]; 2],
    pub triggers: [f32; 2],
}

pub struct PadReader {
    gilrs: gilrs::Gilrs,
    active: Option<gilrs::GamepadId>,
}

impl PadReader {
    pub fn open() -> Result<Self, String> {
        let gilrs = gilrs::Gilrs::new().map_err(|error| format!("Read controllers: {error}"))?;
        Ok(Self {
            gilrs,
            active: None,
        })
    }

    pub fn poll(&mut self) -> PadState {
        use gilrs::{Axis::*, Button as G, ev::AxisOrBtn};
        while let Some(event) = self.gilrs.next_event() {
            let pad = self.gilrs.gamepad(event.id);
            if source_of(pad.name(), pad.vendor_id()) != Source::Synthetic {
                self.active = Some(event.id);
            }
        }
        let Some(pad) = self.active.and_then(|id| self.gilrs.connected_gamepad(id)) else {
            return PadState::default();
        };
        let mut buttons = Buttons::EMPTY;
        for (code, data) in pad.state().buttons() {
            if data.is_pressed()
                && let Some(AxisOrBtn::Btn(raw)) = pad.axis_or_btn_name(code)
                && let Some(button) = map(raw)
            {
                buttons.insert(button);
            }
        }
        let stick = |x, y| [pad.value(x), pad.value(y)];
        let trigger = |b| pad.button_data(b).map_or(0., |d| d.value().clamp(0., 1.));
        PadState {
            buttons,
            sticks: [
                stick(LeftStickX, LeftStickY),
                stick(RightStickX, RightStickY),
            ],
            triggers: [trigger(G::LeftTrigger2), trigger(G::RightTrigger2)],
        }
    }
}
