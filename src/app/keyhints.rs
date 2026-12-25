//! The shortcuts shown next to what they open while Ctrl or Alt is held.
use super::*;
use gpui::Modifiers;
use std::time::Duration;

/// How long the hints stay after the key went up. Some keyboards let go of
/// Ctrl while Fn is held, which is the only way they have to the function keys.
const LINGER: Duration = Duration::from_millis(1200);

#[derive(Default)]
pub(super) struct KeyHints {
    held: Modifiers,
    shown: Option<Shown>,
    /// A key was pressed with what's held: the hints did their job.
    used: bool,
    /// Counts up with each change, so an older wait doesn't hide newer hints.
    turn: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shown {
    pub(super) control: bool,
    pub(super) shift: bool,
}

impl KeyHints {
    pub(super) fn shown(&self) -> Option<Shown> {
        self.shown
    }

    /// Whether Ctrl's hints are up.
    pub(super) fn control(&self) -> Option<Shown> {
        self.shown.filter(|shown| shown.control)
    }

    /// Take in what's held now. The turn to end with [`Self::end`] later, if
    /// the hints stay a little longer.
    fn hold(&mut self, held: Modifiers) -> Option<u32> {
        let before = std::mem::replace(&mut self.held, held);
        self.turn = self.turn.wrapping_add(1);
        // The desktop's own shortcuts have the Super key.
        if held.platform {
            self.shown = None;
            self.used = true;
            return None;
        }
        if held.control || held.alt {
            // Letting go of Super isn't asking for hints.
            if !before.control && !before.alt && !before.platform {
                self.used = false;
            }
            self.shown = (!self.used).then_some(Shown {
                control: held.control,
                shift: held.shift,
            });
            return None;
        }
        if self.used {
            self.shown = None;
        }
        self.shown.map(|_| self.turn)
    }

    fn end(&mut self, turn: u32) {
        if self.turn == turn {
            self.shown = None;
        }
    }

    /// The window lost the keyboard, and won't hear which keys go up.
    fn leave(&mut self) {
        *self = Self {
            turn: self.turn.wrapping_add(1),
            ..Self::default()
        };
    }

    /// A key was pressed: from now on the hints go as soon as what's held does.
    pub(super) fn press(&mut self) {
        self.used = true;
    }
}

impl Desktop {
    pub(super) fn hold_modifiers(&mut self, held: Modifiers, cx: &mut Context<Self>) {
        let before = self.ui.hints.shown;
        if let Some(turn) = self.ui.hints.hold(held) {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(LINGER).await;
                let _ = this.update(cx, |this, cx| {
                    this.ui.hints.end(turn);
                    cx.notify();
                });
            })
            .detach();
        }
        if self.ui.hints.shown != before {
            cx.notify();
        }
    }

    pub(super) fn forget_modifiers(&mut self, cx: &mut Context<Self>) {
        self.ui.hints.leave();
        cx.notify();
    }
}

/// `event` as it was meant. While another window has the keyboard, it still
/// has the Ctrl that was held when the focus went there.
pub(super) fn scrolled(event: &ScrollEvent, window: &Window) -> ScrollEvent {
    let mut event = event.clone();
    if !window.is_window_active() {
        event.modifiers = Modifiers::default();
    }
    event
}

#[cfg(test)]
mod tests {
    use super::{KeyHints, Modifiers, Shown};

    const CTRL: Modifiers = Modifiers {
        control: true,
        alt: false,
        shift: false,
        platform: false,
        function: false,
    };
    const NONE: Modifiers = Modifiers {
        control: false,
        ..CTRL
    };
    const CTRL_SUPER: Modifiers = Modifiers {
        platform: true,
        ..CTRL
    };
    const SHOWN: Option<Shown> = Some(Shown {
        control: true,
        shift: false,
    });

    #[test]
    fn hints_wait_a_little_after_ctrl_goes_up() {
        let mut hints = KeyHints::default();
        assert_eq!(hints.hold(CTRL), None);
        assert_eq!(hints.shown(), SHOWN);
        let turn = hints.hold(NONE).expect("they stay for now");
        assert_eq!(hints.shown(), SHOWN);
        hints.end(turn);
        assert_eq!(hints.shown(), None);
    }

    #[test]
    fn an_older_wait_leaves_newer_hints_alone() {
        let mut hints = KeyHints::default();
        hints.hold(CTRL);
        let turn = hints.hold(NONE).unwrap();
        hints.hold(CTRL);
        hints.end(turn);
        assert_eq!(hints.shown(), SHOWN);
    }

    #[test]
    fn after_a_shortcut_they_go_with_ctrl() {
        let mut hints = KeyHints::default();
        hints.hold(CTRL);
        hints.press();
        assert_eq!(hints.shown(), SHOWN);
        assert_eq!(hints.hold(NONE), None);
        assert_eq!(hints.shown(), None);
        hints.hold(CTRL);
        assert_eq!(hints.shown(), SHOWN);
    }

    #[test]
    fn a_shortcut_of_the_desktop_shows_none() {
        let mut hints = KeyHints::default();
        hints.hold(CTRL);
        hints.hold(CTRL_SUPER);
        assert_eq!(hints.shown(), None);
        // Super goes up first.
        hints.hold(CTRL);
        assert_eq!(hints.shown(), None);
        hints.hold(NONE);
        hints.hold(CTRL);
        assert_eq!(hints.shown(), SHOWN);
    }

    #[test]
    fn leaving_the_window_forgets_what_is_held() {
        let mut hints = KeyHints::default();
        hints.hold(CTRL);
        hints.leave();
        assert_eq!(hints.shown(), None);
        // Back with nothing held.
        assert_eq!(hints.hold(NONE), None);
        assert_eq!(hints.shown(), None);
    }
}
