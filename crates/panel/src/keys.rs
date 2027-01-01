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
    Smaller,
    Larger,
    Accept,
    Back,
    /// Only while something is typed.
    Erase,
}

/// How long an arrow is held until it repeats, and how often then.
const REPEATS_AFTER_MS: u64 = 380;
const REPEATS_EVERY_MS: u64 = 85;
/// How far a stick is pushed to count as an arrow.
const STICK: i16 = 18_000;

impl Press {
    const ALL: [Self; 11] = [
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
        Self::PageBefore,
        Self::PageAfter,
        Self::Smaller,
        Self::Larger,
        Self::Accept,
        Self::Back,
        Self::Erase,
    ];

    fn repeats(self) -> bool {
        !matches!(self, Self::Accept | Self::Back)
    }

    /// Windows' key codes. While something is typed, only what types nothing.
    fn keys(self, is_typing: bool) -> &'static [u8] {
        if is_typing {
            match self {
                Self::Accept => return &[0x0d],
                Self::Back => return &[0x1b],
                Self::Erase => return &[0x08],
                Self::Smaller | Self::Larger => return &[],
                _ => {}
            }
        }
        match self {
            Self::Up => &[0x26],
            Self::Down => &[0x28],
            Self::Left => &[0x25],
            Self::Right => &[0x27],
            Self::PageBefore => &[0x21],
            // Page down and tab.
            Self::PageAfter => &[0x22, 0x09],
            // On the keypad and beside backspace.
            Self::Smaller => &[0x6d, 0xbd],
            Self::Larger => &[0x6b, 0xbb],
            // Enter and the space bar.
            Self::Accept => &[0x0d, 0x20],
            // Escape and backspace.
            Self::Back => &[0x1b, 0x08],
            Self::Erase => &[],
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
            Self::Smaller => 0x4000,
            Self::Larger => 0x8000,
            Self::Accept => 0x1000,
            Self::Back => 0x2000,
            Self::Erase => 0,
        }
    }

    fn is_held(self, input: &InputState, is_typing: bool) -> bool {
        self.keys(is_typing).iter().any(|key| input.key(*key))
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

/// One that's held.
#[derive(Clone, Copy, Debug)]
struct Held {
    /// When it counts as pressed again.
    again: u64,
    times: u32,
}

/// What was held at the last look.
#[derive(Clone, Debug, Default)]
pub struct Keys {
    held: [Option<Held>; Press::ALL.len()],
    /// The left mouse button.
    is_down: bool,
    has_looked: bool,
}

impl Keys {
    /// What was pressed since the last look, each with how often it was before
    /// while it's held. What is held at the first look was meant for the game.
    pub fn look(&mut self, input: &InputState, now_ms: u64, is_typing: bool) -> Vec<(Press, u32)> {
        let is_first = !std::mem::replace(&mut self.has_looked, true);
        let mut pressed = Vec::new();
        for (press, held) in Press::ALL.into_iter().zip(&mut self.held) {
            if !input.foreground() || !press.is_held(input, is_typing) {
                *held = None;
                continue;
            }
            let (wait, times) = match *held {
                None => (REPEATS_AFTER_MS, 0),
                Some(held) if press.repeats() && now_ms >= held.again => {
                    (REPEATS_EVERY_MS, held.times + 1)
                }
                Some(_) => continue,
            };
            // Not before it has been let go.
            let again = if is_first { u64::MAX } else { now_ms + wait };
            *held = Some(Held { again, times });
            if !is_first {
                pressed.push((press, times));
            }
        }
        pressed
    }

    /// Whether something the panel reacts to is held right now.
    pub fn is_held(input: &InputState) -> bool {
        Press::ALL
            .into_iter()
            .any(|press| press.is_held(input, false))
            || input.mouse_buttons & 1 != 0
    }

    /// Whether the left mouse button went down (`true`) or up since the last
    /// look.
    pub fn mouse(&mut self, input: &InputState) -> Option<bool> {
        let is_down = input.foreground() && input.mouse_buttons & 1 != 0;
        let was_down = std::mem::replace(&mut self.is_down, is_down);
        (is_down != was_down).then_some(is_down)
    }
}
