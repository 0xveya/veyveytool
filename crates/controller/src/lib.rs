//! Controller-triggered hotkeys: recognize chords (R1+R2 held together) and
//! sequences (R1 twice, or Select then R1+R2) from normalized button events.
//!
//! The recognizer knows nothing about devices, games or what a binding runs.
//! A backend (evdev, XInput, SDL, Steam Input...) turns its events into
//! [`Event`]s with a monotonic timestamp; the caller feeds them to
//! [`Recognizer::event`], calls [`Recognizer::tick`] by
//! [`Recognizer::next_deadline`], and routes the returned binding ids to its
//! own typed commands.
//!
//! Semantics:
//! - A **step** is the set of buttons held when a button goes down. A binding
//!   is one step (a chord) or several in order (a sequence); consecutive steps
//!   must start within [`Timing::step_gap`] of each other.
//! - Holding a chord fires it once. Releasing one of its buttons and pressing
//!   it again fires it again. Releases never fire or start a step.
//! - When a binding is also the start of a longer one (R1 versus R1+R2, or R1
//!   versus R1 twice), the shorter fires only once the longer can no longer
//!   happen: after [`Timing::chord_window`] (or as soon as a button is let go)
//!   for a bigger chord, after [`Timing::step_gap`] for a longer sequence.
//! - A sequence that ends before any binding is complete runs what its steps do
//!   on their own, longest first: with R1 and R1 three times, two taps are R1
//!   twice. Steps that do nothing on their own are dropped, so a stray press
//!   doesn't block the next gesture.
//! - Events from [`Source::Synthetic`] devices (input this app generates) are
//!   ignored. While a gesture is in progress only the device that started it
//!   counts, so Steam Input's virtual pad mirroring a physical one never
//!   triggers twice.
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr, time::Duration};

#[cfg(feature = "listen")]
mod listen;
#[cfg(feature = "listen")]
pub use listen::{Listener, PadReader, PadState, Signal, listen};
mod record;
pub use record::Recorder;

/// A normalized controller button, named after the Xbox/PlayStation layout
/// (South is A/Cross, East is B/Circle).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Button {
    South,
    East,
    West,
    North,
    L1,
    R1,
    L2,
    R2,
    L3,
    R3,
    Select,
    Start,
    Guide,
    Up,
    Down,
    Left,
    Right,
}

impl Button {
    pub const ALL: [Self; 17] = [
        Self::South,
        Self::East,
        Self::West,
        Self::North,
        Self::L1,
        Self::R1,
        Self::L2,
        Self::R2,
        Self::L3,
        Self::R3,
        Self::Select,
        Self::Start,
        Self::Guide,
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
    ];

    fn bit(self) -> u32 {
        1 << self as u32
    }

    /// The button named `text` (its label, or a common alias such as RB, LT,
    /// Cross or Back), ignoring case.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|b| b.label().eq_ignore_ascii_case(&text))
            .or(match text.as_str() {
                "cross" => Some(Self::South),
                "circle" => Some(Self::East),
                "square" => Some(Self::West),
                "triangle" => Some(Self::North),
                "lb" => Some(Self::L1),
                "rb" => Some(Self::R1),
                "lt" => Some(Self::L2),
                "rt" => Some(Self::R2),
                "ls" => Some(Self::L3),
                "rs" => Some(Self::R3),
                "back" | "share" | "view" => Some(Self::Select),
                "options" | "menu" => Some(Self::Start),
                "home" | "ps" | "mode" => Some(Self::Guide),
                _ => None,
            })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::South => "A",
            Self::East => "B",
            Self::West => "X",
            Self::North => "Y",
            Self::L1 => "L1",
            Self::R1 => "R1",
            Self::L2 => "L2",
            Self::R2 => "R2",
            Self::L3 => "L3",
            Self::R3 => "R3",
            Self::Select => "Select",
            Self::Start => "Start",
            Self::Guide => "Guide",
            Self::Up => "Up",
            Self::Down => "Down",
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }
}

/// A set of buttons, as a bit mask (no allocation).
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Buttons(u32);

impl Buttons {
    pub const EMPTY: Self = Self(0);

    pub fn of(buttons: &[Button]) -> Self {
        Self(buttons.iter().fold(0, |mask, b| mask | b.bit()))
    }

    pub fn contains(self, button: Button) -> bool {
        self.0 & button.bit() != 0
    }

    pub fn insert(&mut self, button: Button) {
        self.0 |= button.bit();
    }

    pub fn remove(&mut self, button: Button) {
        self.0 &= !button.bit();
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Every button of `self` is in `other`.
    pub fn is_subset(self, other: Self) -> bool {
        self.0 & !other.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = Button> {
        Button::ALL.into_iter().filter(move |b| self.contains(*b))
    }
}

impl fmt::Debug for Buttons {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_string())
    }
}

impl fmt::Display for Buttons {
    /// "R1+R2"
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let labels: Vec<_> = self.iter().map(Button::label).collect();
        f.write_str(&labels.join("+"))
    }
}

/// One or more steps; one step is a chord, several are a sequence.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Gesture(Vec<Buttons>);

impl Gesture {
    pub fn chord(buttons: &[Button]) -> Self {
        Self(vec![Buttons::of(buttons)])
    }

    pub fn sequence(steps: &[&[Button]]) -> Self {
        Self(steps.iter().map(|s| Buttons::of(s)).collect())
    }

    pub fn steps(&self) -> &[Buttons] {
        &self.0
    }
}

impl FromStr for Gesture {
    type Err = String;

    /// "R1+R2" (a chord) or "R1, R1" / "Select, R1+R2" (a sequence).
    fn from_str(text: &str) -> Result<Self, String> {
        let steps = text
            .split(',')
            .map(|step| {
                let mut buttons = Buttons::EMPTY;
                for name in step.split('+') {
                    let button = Button::parse(name)
                        .ok_or_else(|| format!("Unknown controller button {:?}", name.trim()))?;
                    buttons.insert(button);
                }
                Ok(buttons)
            })
            .collect::<Result<Vec<_>, String>>()?;
        if steps.is_empty() || steps.iter().any(|s| s.is_empty()) {
            return Err("Name at least one button".into());
        }
        Ok(Self(steps))
    }
}

impl fmt::Debug for Gesture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_string())
    }
}

impl fmt::Display for Gesture {
    /// "R1, R1" or "Select, R1+R2"
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let steps: Vec<_> = self.0.iter().map(Buttons::to_string).collect();
        f.write_str(&steps.join(", "))
    }
}

/// Where an event came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// A controller as the system reports it.
    Physical,
    /// A remapping layer's virtual pad (Steam Input, DS4Windows...).
    Virtual,
    /// A virtual pad this app drives itself; never triggers bindings.
    Synthetic,
}

/// Stable identity of a device for as long as it stays connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DeviceId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub device: DeviceId,
    pub source: Source,
    pub button: Button,
    pub pressed: bool,
    /// Monotonic time since any fixed point (e.g. an `Instant` at startup).
    pub at: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timing {
    /// How long a smaller chord waits for a bigger one to form (R1 → R1+R2).
    pub chord_window: Duration,
    /// Longest pause between two steps of a sequence.
    pub step_gap: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            chord_window: Duration::from_millis(150),
            step_gap: Duration::from_millis(400),
        }
    }
}

/// Bindings that can't be told apart.
#[derive(Debug, PartialEq, Eq)]
pub enum Invalid {
    Empty {
        index: usize,
    },
    Duplicate {
        first: usize,
        second: usize,
        gesture: String,
    },
}

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty { index } => write!(f, "binding {} has no buttons", index + 1),
            Self::Duplicate {
                first,
                second,
                gesture,
            } => write!(
                f,
                "bindings {} and {} both use {gesture}",
                first + 1,
                second + 1
            ),
        }
    }
}

impl std::error::Error for Invalid {}

/// A binding that matched but waits for a bigger chord, until its time is up
/// or a button is let go.
#[derive(Clone, Copy, Debug)]
struct Pending {
    binding: usize,
    deadline: Duration,
    /// Whether a longer sequence starts with it too.
    longer: bool,
}

pub struct Recognizer<Id> {
    bindings: Vec<(Id, Gesture)>,
    timing: Timing,
    /// Buttons held per device.
    held: Vec<(DeviceId, Buttons)>,
    /// The device driving the current gesture.
    active: Option<DeviceId>,
    /// Steps of the sequence in progress and when the last one started.
    progress: Vec<Buttons>,
    last_step: Duration,
    /// Every button of the last step has stayed down since it was pressed,
    /// so a press now may still be part of the same chord.
    intact: bool,
    pending: Option<Pending>,
}

impl<Id: Clone> Recognizer<Id> {
    /// Bindings must be non-empty and distinct.
    pub fn new(bindings: Vec<(Id, Gesture)>, timing: Timing) -> Result<Self, Invalid> {
        for (index, (_, gesture)) in bindings.iter().enumerate() {
            if gesture.0.is_empty() || gesture.0.iter().any(|s| s.is_empty()) {
                return Err(Invalid::Empty { index });
            }
            if let Some(first) = bindings[..index].iter().position(|(_, g)| g == gesture) {
                return Err(Invalid::Duplicate {
                    first,
                    second: index,
                    gesture: gesture.to_string(),
                });
            }
        }
        Ok(Self {
            bindings,
            timing,
            held: Vec::new(),
            active: None,
            progress: Vec::new(),
            last_step: Duration::ZERO,
            intact: false,
            pending: None,
        })
    }

    /// When [`Self::tick`] next has something to do, if ever.
    pub fn next_deadline(&self) -> Option<Duration> {
        let gap = (!self.progress.is_empty()).then(|| self.last_step + self.timing.step_gap);
        match (self.pending.map(|p| p.deadline), gap) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Fire what waited long enough and forget sequences that timed out.
    pub fn tick(&mut self, now: Duration) -> Vec<Id> {
        let mut fired = Vec::new();
        if self.pending.is_some_and(|p| now >= p.deadline) {
            self.chord_is_whole(&mut fired);
        }
        if !self.progress.is_empty() && now >= self.last_step + self.timing.step_gap {
            self.give_up(&mut fired);
        }
        self.release_lock();
        fired
    }

    pub fn event(&mut self, event: Event) -> Vec<Id> {
        if event.source == Source::Synthetic {
            return Vec::new();
        }
        let mut fired = self.tick(event.at);
        let held = self.held_mut(event.device);
        let before = *held;
        if event.pressed {
            held.insert(event.button);
        } else {
            held.remove(event.button);
        }
        let now_held = *held;
        if before == now_held {
            // Key repeat or a release of something never seen pressed.
            return fired;
        }
        if self.active.is_some_and(|d| d != event.device) {
            // Another device (e.g. Steam Input's mirror) during a gesture.
            return fired;
        }
        if !event.pressed {
            if self
                .progress
                .last()
                .is_some_and(|last| last.contains(event.button))
            {
                self.intact = false;
                self.chord_is_whole(&mut fired);
            }
            self.release_lock();
            return fired;
        }
        self.active = Some(event.device);
        self.step(now_held, event.at, &mut fired);
        self.release_lock();
        fired
    }

    /// The chord that waits can't grow anymore, by time or because a button of
    /// it was let go. It fires, unless it can still be the start of a sequence.
    fn chord_is_whole(&mut self, fired: &mut Vec<Id>) {
        if let Some(pending) = self.pending.take()
            && !pending.longer
        {
            fired.push(self.bindings[pending.binding].0.clone());
            self.progress.clear();
        }
    }

    /// The sequence in progress ends here: fire what its steps do without the
    /// ones that never came.
    fn give_up(&mut self, fired: &mut Vec<Id>) {
        self.pending = None;
        let mut steps = std::mem::take(&mut self.progress);
        while !steps.is_empty() {
            self.settle_start(&mut steps, fired);
        }
    }

    /// Take the longest binding `steps` starts with off them and fire it, or
    /// drop the first step if there is none.
    fn settle_start(&self, steps: &mut Vec<Buttons>, fired: &mut Vec<Id>) {
        let longest = self
            .bindings
            .iter()
            .filter(|(_, gesture)| steps.starts_with(&gesture.0))
            .max_by_key(|(_, gesture)| gesture.0.len());
        let used = longest.map_or(1, |(id, gesture)| {
            fired.push(id.clone());
            gesture.0.len()
        });
        steps.drain(..used);
    }

    /// A controller is gone, with whatever was held on it: its gesture ends,
    /// and any other device may start the next one.
    pub fn disconnect(&mut self, device: DeviceId) {
        self.held.retain(|(d, _)| *d != device);
        if self.active == Some(device) {
            self.active = None;
            self.pending = None;
            self.progress.clear();
        }
    }

    fn held_mut(&mut self, device: DeviceId) -> &mut Buttons {
        let index = match self.held.iter().position(|(d, _)| *d == device) {
            Some(index) => index,
            None => {
                self.held.push((device, Buttons::EMPTY));
                self.held.len() - 1
            }
        };
        &mut self.held[index].1
    }

    /// With nothing held, waiting or in progress, any device may start next.
    fn release_lock(&mut self) {
        if let Some(device) = self.active
            && self.pending.is_none()
            && self.progress.is_empty()
            && self
                .held
                .iter()
                .find(|(d, _)| *d == device)
                .is_none_or(|(_, b)| b.is_empty())
        {
            self.active = None;
        }
    }

    /// A button went down with `held` now held.
    fn step(&mut self, held: Buttons, at: Duration, fired: &mut Vec<Id>) {
        // The last step is still being pressed together: grow it into the
        // bigger chord instead of starting a new step.
        let grows = self.intact
            && at <= self.last_step + self.timing.chord_window
            && self
                .progress
                .last()
                .is_some_and(|last| last.is_subset(held));
        self.intact = true;
        if grows {
            let mut grown = self.progress.clone();
            grown.pop();
            grown.push(held);
            if self.evaluate(&grown, at, fired) {
                return;
            }
            // It grew into nothing, so it was a step of its own.
            self.give_up(fired);
        }
        self.last_step = at;
        self.pending = None;
        let mut steps = std::mem::take(&mut self.progress);
        steps.push(held);
        while !steps.is_empty() && !self.evaluate(&steps, at, fired) {
            self.settle_start(&mut steps, fired);
        }
    }

    /// Match `sequence` (ending in the step just pressed). Returns false when
    /// no binding matches it or starts with it.
    fn evaluate(&mut self, sequence: &[Buttons], at: Duration, fired: &mut Vec<Id>) -> bool {
        let n = sequence.len();
        let exact = self.bindings.iter().position(|(_, g)| g.0 == sequence);
        let prefix = &sequence[..n - 1];
        // A bigger chord at this step, after the same earlier steps.
        let bigger = self.bindings.iter().any(|(_, g)| {
            g.0.len() >= n
                && g.0[..n - 1] == *prefix
                && g.0[n - 1] != sequence[n - 1]
                && sequence[n - 1].is_subset(g.0[n - 1])
        });
        // A longer sequence starting with exactly these steps.
        let longer = self
            .bindings
            .iter()
            .any(|(_, g)| g.0.len() > n && g.0[..n] == *sequence);
        if exact.is_none() && !bigger && !longer {
            return false;
        }
        self.progress = sequence.to_vec();
        self.pending = None;
        match exact {
            Some(binding) if bigger => {
                self.pending = Some(Pending {
                    binding,
                    deadline: at + self.timing.chord_window,
                    longer,
                });
            }
            Some(binding) if !longer => {
                fired.push(self.bindings[binding].0.clone());
                self.progress.clear();
            }
            // Fires when nothing follows it in time.
            _ => {}
        }
        true
    }
}

#[cfg(test)]
mod tests;
