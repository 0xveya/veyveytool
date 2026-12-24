//! Recording a gesture from the controller itself, for binding fields.
use super::*;

/// The most steps a recorded sequence keeps.
const MAX_STEPS: usize = 4;

/// Records the steps someone presses until every button has been let go for
/// [`Timing::step_gap`]: a chord when they press buttons together, a
/// sequence when they press several in a row.
pub struct Recorder {
    timing: Timing,
    device: Option<DeviceId>,
    held: Buttons,
    steps: Vec<Buttons>,
    last_step: Duration,
    intact: bool,
    released: Option<Duration>,
}

impl Recorder {
    pub fn new(timing: Timing) -> Self {
        Self {
            timing,
            device: None,
            held: Buttons::EMPTY,
            steps: Vec::new(),
            last_step: Duration::ZERO,
            intact: false,
            released: None,
        }
    }

    pub fn event(&mut self, event: Event) {
        if event.source == Source::Synthetic
            || self.device.is_some_and(|d| d != event.device)
            // A button that was down before recording picks no controller.
            || (self.device.is_none() && !event.pressed)
        {
            return;
        }
        self.device = Some(event.device);
        let before = self.held;
        if event.pressed {
            self.held.insert(event.button);
        } else {
            self.held.remove(event.button);
        }
        if before == self.held {
            return;
        }
        if !event.pressed {
            if self.steps.last().is_some_and(|s| s.contains(event.button)) {
                self.intact = false;
            }
            if self.held.is_empty() {
                self.released = Some(event.at);
            }
            return;
        }
        self.released = None;
        let grows = self.intact
            && event.at <= self.last_step + self.timing.chord_window
            && self.steps.last().is_some_and(|s| s.is_subset(self.held));
        if grows {
            self.steps.pop();
        } else {
            self.last_step = event.at;
        }
        if self.steps.len() < MAX_STEPS {
            self.steps.push(self.held);
            self.intact = true;
        }
    }

    /// The controller is gone. What was still held on it is never let go, so
    /// recording starts over, with any controller.
    pub fn disconnect(&mut self, device: DeviceId) {
        if self.device == Some(device) && !self.held.is_empty() {
            *self = Self::new(self.timing);
        }
    }

    /// The recorded gesture once everything has been let go long enough.
    pub fn finish(&self, now: Duration) -> Option<Gesture> {
        let released = self.released?;
        (!self.steps.is_empty() && now >= released + self.timing.step_gap)
            .then(|| Gesture(self.steps.clone()))
    }
}
