//! From what is held down to what was pressed.
use veyveytool_overlay::InputState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Up,
    Down,
    Left,
    Right,
    PageBefore,
    PageAfter,
    Accept,
    Back,
}

/// How long an arrow is held until it repeats, and how often then.
const REPEATS_AFTER_MS: u64 = 380;
const REPEATS_EVERY_MS: u64 = 85;
/// How far a stick is pushed to count as an arrow.
const STICK: i16 = 18_000;

impl Press {
    const ALL: [Self; 8] = [
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
        Self::PageBefore,
        Self::PageAfter,
        Self::Accept,
        Self::Back,
    ];

    fn repeats(self) -> bool {
        matches!(self, Self::Up | Self::Down)
    }

    /// Windows' key codes.
    fn keys(self) -> &'static [u8] {
        match self {
            Self::Up => &[0x26],
            Self::Down => &[0x28],
            Self::Left => &[0x25],
            Self::Right => &[0x27],
            Self::PageBefore => &[0x21],
            // Page down and tab.
            Self::PageAfter => &[0x22, 0x09],
            // Enter and the space bar.
            Self::Accept => &[0x0d, 0x20],
            // Escape and backspace.
            Self::Back => &[0x1b, 0x08],
        }
    }

    /// XInput's buttons.
    fn button(self) -> u16 {
        match self {
            Self::Up => 0x1,
            Self::Down => 0x2,
            Self::Left => 0x4,
            Self::Right => 0x8,
            Self::PageBefore => 0x100,
            Self::PageAfter => 0x200,
            Self::Accept => 0x1000,
            Self::Back => 0x2000,
        }
    }

    fn is_held(self, input: &InputState) -> bool {
        self.keys().iter().any(|key| input.key(*key))
            || input.pad.is_some_and(|pad| {
                let [x, y] = pad.left_stick;
                pad.buttons & self.button() != 0
                    || match self {
                        Self::Up => y > STICK && y >= x.saturating_abs(),
                        Self::Down => y < -STICK && y <= -x.saturating_abs(),
                        Self::Left => x < -STICK && x < -y.saturating_abs(),
                        Self::Right => x > STICK && x > y.saturating_abs(),
                        _ => false,
                    }
            })
    }
}

/// What was held at the last look.
#[derive(Clone, Debug, Default)]
pub struct Keys {
    /// When each one counts as pressed again, if it's held.
    held: [Option<u64>; Press::ALL.len()],
    is_clicked: bool,
    has_looked: bool,
}

impl Keys {
    /// What was pressed since the last look. What is held at the first one
    /// was meant for the game.
    pub fn look(&mut self, input: &InputState, now_ms: u64) -> Vec<Press> {
        let is_first = !std::mem::replace(&mut self.has_looked, true);
        let mut pressed = Vec::new();
        for (press, again) in Press::ALL.into_iter().zip(&mut self.held) {
            if !input.foreground() || !press.is_held(input) {
                *again = None;
                continue;
            }
            let wait = match *again {
                None => REPEATS_AFTER_MS,
                Some(at) if press.repeats() && now_ms >= at => REPEATS_EVERY_MS,
                Some(_) => continue,
            };
            if is_first {
                // Not before it has been let go.
                *again = Some(u64::MAX);
            } else {
                *again = Some(now_ms + wait);
                pressed.push(press);
            }
        }
        pressed
    }

    /// Whether something the panel reacts to is held right now.
    pub fn is_held(input: &InputState) -> bool {
        Press::ALL.into_iter().any(|press| press.is_held(input)) || input.mouse_buttons & 1 != 0
    }

    /// Whether the left mouse button went down since the last look.
    pub fn clicked(&mut self, input: &InputState) -> bool {
        let is_down = input.foreground() && input.mouse_buttons & 1 != 0;
        let was_down = std::mem::replace(&mut self.is_clicked, is_down);
        is_down && !was_down
    }
}
