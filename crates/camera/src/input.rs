//! Camera controls. Key names follow the desktop shortcut editor.
use super::*;
use std::collections::BTreeSet;
pub use veyveytool_controller::Button;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Device {
    KeyboardMouse,
    Gamepad,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Axis {
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
/// Speeds are per 60 Hz frame, shake frequencies in Hz.
pub struct Settings {
    pub device: Device,
    pub movement_speed: f32,
    pub fast_multiplier: f32,
    pub slow_multiplier: f32,
    pub up_multiplier: f32,
    pub rotation_speed: f32,
    pub mouse_sensitivity: f32,
    pub invert_y: bool,
    pub zoom_speed: f32,
    /// Seconds in which flying gets most of the way to a new speed; 0 follows
    /// the keys at once.
    pub movement_glide: f32,
    /// The same for turning and tilting.
    pub rotation_glide: f32,
    /// The same for the field of view.
    pub zoom_glide: f32,
    pub shake_frequency_movement: f32,
    pub shake_frequency_rotation: f32,
    pub shake_movement_strength: f32,
    pub shake_rotation_strength: f32,
    pub move_stick: Axis,
    pub look_stick: Axis,
    pub up_trigger: Axis,
    pub down_trigger: Axis,
    pub skip_frames: u32,
    /// Stick travel (0 to 1) ignored around the centre, so a resting stick
    /// never moves the camera.
    pub stick_deadzone: f32,
    /// Trigger travel (0 to 1) ignored at rest.
    pub trigger_deadzone: f32,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            device: Device::Both,
            movement_speed: 0.03,
            fast_multiplier: 5.,
            slow_multiplier: 0.1,
            up_multiplier: 0.7,
            rotation_speed: 0.02,
            mouse_sensitivity: 0.2,
            invert_y: false,
            zoom_speed: 0.002,
            movement_glide: 0.12,
            rotation_glide: 0.06,
            zoom_glide: 0.12,
            shake_frequency_movement: 0.,
            shake_frequency_rotation: 0.,
            shake_movement_strength: 0.,
            shake_rotation_strength: 0.,
            move_stick: Axis::Left,
            look_stick: Axis::Right,
            up_trigger: Axis::Left,
            down_trigger: Axis::Right,
            skip_frames: 1,
            stick_deadzone: 0.18,
            trigger_deadzone: 0.08,
        }
    }
}

/// How flying feels: the part of [`Settings`] people adjust.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feel {
    /// Flying speed, 1 being the usual one.
    pub speed: f32,
    /// Turning speed, 1 being the usual one.
    pub turning: f32,
    /// Seconds in which flying gets most of the way to a new speed.
    pub smoothness: f32,
    pub invert_y: bool,
}

impl Feel {
    pub const SPEED: [f32; 2] = [0.1, 5.];
    pub const TURNING: [f32; 2] = [0.1, 3.];
    pub const SMOOTHNESS: [f32; 2] = [0., 1.];
}

impl Settings {
    pub fn feel(&self) -> Feel {
        let usual = Self::default();
        Feel {
            speed: self.movement_speed / usual.movement_speed,
            turning: self.rotation_speed / usual.rotation_speed,
            smoothness: self.movement_glide,
            invert_y: self.invert_y,
        }
    }

    /// Turning and zooming get smoother along with flying.
    pub fn set_feel(&mut self, feel: Feel) {
        let usual = Self::default();
        let within = |value: f32, [min, max]: [f32; 2], other: f32| {
            if value.is_finite() {
                value.clamp(min, max)
            } else {
                other
            }
        };
        self.movement_speed = usual.movement_speed * within(feel.speed, Feel::SPEED, 1.);
        self.rotation_speed = usual.rotation_speed * within(feel.turning, Feel::TURNING, 1.);
        let glide = within(feel.smoothness, Feel::SMOOTHNESS, usual.movement_glide);
        self.movement_glide = glide;
        let ratio = glide / usual.movement_glide;
        self.rotation_glide = usual.rotation_glide * ratio;
        self.zoom_glide = usual.zoom_glide * ratio;
        self.invert_y = feel.invert_y;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Key {
    /// A digit or an uppercase letter.
    Char(#[serde(deserialize_with = "uppercase")] char),
    F(u8),
    Num(u8),
    NumAdd,
    NumSubtract,
    NumMultiply,
    NumDivide,
    NumDecimal,
    Insert,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
    Space,
    Pause,
    ScrollLock,
}

/// The key picker used to store letters in lowercase.
fn uppercase<'de, D: serde::Deserializer<'de>>(from: D) -> Result<char, D::Error> {
    Ok(char::deserialize(from)?.to_ascii_uppercase())
}

impl Key {
    /// Every key that reaches the camera; punctuation doesn't.
    pub fn all() -> impl Iterator<Item = Key> {
        use Key::*;
        let rest = [
            NumAdd,
            NumSubtract,
            NumMultiply,
            NumDivide,
            NumDecimal,
            Insert,
            Delete,
            Home,
            End,
            PageUp,
            PageDown,
            Up,
            Down,
            Left,
            Right,
            Space,
            Pause,
            ScrollLock,
        ];
        (1..=24)
            .map(F)
            .chain((0..=9).map(Num))
            .chain(rest)
            .chain(('A'..='Z').chain('0'..='9').map(Char))
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Modifiers {
    pub alt: bool,
    pub ctrl: bool,
    pub shift: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Chord {
    Key(Key, Modifiers),
    Pad(Button, Option<Button>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
pub enum Slot {
    One,
    Two,
    Three,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Action {
    ToggleCamera,
    ToggleInput,
    ToggleLock,
    ToggleHud,
    TogglePause,
    SkipFrames,
    DecreaseFov,
    IncreaseFov,
    ResetFov,
    MoveLeft,
    MoveRight,
    MoveForward,
    MoveBackward,
    MoveUp,
    MoveDown,
    TurnUp,
    TurnDown,
    TurnLeft,
    TurnRight,
    TiltLeft,
    TiltRight,
    ResetTilt,
    QuarterRollLeft,
    QuarterRollRight,
    Faster,
    Slower,
    MovePlayer,
    AddPath,
    DeletePath,
    AddNode,
    ReplaceNode,
    InsertBefore,
    InsertAfter,
    DeleteNode,
    FirstNode,
    LastNode,
    NextNode,
    PreviousNode,
    PlayPause,
    Stop,
    ToggleSpeed,
    DecreaseSpeed,
    IncreaseSpeed,
    Earlier,
    Later,
    ToggleTimeOverride,
    Save(Slot),
    Recall(Slot),
}

impl Action {
    pub(crate) fn continuous_camera(self) -> bool {
        use Action::*;
        matches!(
            self,
            DecreaseFov
                | IncreaseFov
                | MoveLeft
                | MoveRight
                | MoveForward
                | MoveBackward
                | MoveUp
                | MoveDown
                | TurnUp
                | TurnDown
                | TurnLeft
                | TurnRight
                | TiltLeft
                | TiltRight
        )
    }
    pub fn held(self) -> bool {
        use Action::*;
        self.continuous_camera()
            || matches!(
                self,
                Faster | Slower | MovePlayer | Earlier | Later | DecreaseSpeed | IncreaseSpeed
            )
    }
}

/// Raw controller state: sticks positive right/up, triggers from 0 to 1.
/// The controller applies [`Settings::stick_deadzone`] and
/// [`Settings::trigger_deadzone`].
#[derive(Clone, Debug, Default)]
pub struct Gamepad {
    pub buttons: BTreeSet<Button>,
    pub sticks: [Vec2; 2],
    pub triggers: [f32; 2],
}

/// Radial deadzone rescaled so output starts at 0 just past the edge and
/// still reaches 1 at full tilt.
pub fn stick_deadzone(stick: Vec2, deadzone: f32) -> Vec2 {
    let length = stick.length();
    if !length.is_finite() || length <= deadzone {
        return Vec2::ZERO;
    }
    let deadzone = deadzone.clamp(0., 0.95);
    let scaled = ((length - deadzone) / (1. - deadzone)).min(1.);
    stick * (scaled / length)
}

/// Linear deadzone for a trigger, rescaled to 0..1.
pub fn trigger_deadzone(value: f32, deadzone: f32) -> f32 {
    let deadzone = deadzone.clamp(0., 0.95);
    if !value.is_finite() || value <= deadzone {
        return 0.;
    }
    ((value - deadzone) / (1. - deadzone)).min(1.)
}

#[derive(Clone, Debug, Default)]
pub struct Input {
    pub keys: BTreeSet<Key>,
    pub modifiers: Modifiers,
    /// Pixels since the previous tick, positive right/down.
    pub mouse_delta: Vec2,
    pub gamepad: Gamepad,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bindings(pub Vec<(Action, Chord)>);

/// A keyboard layout for the camera. Gamepad bindings are the same in both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Keymap {
    /// Numpad to fly, for full-size keyboards.
    Numpad,
    /// WASD to fly, for keyboards without a numpad.
    Wasd,
}

impl Keymap {
    pub const ALL: [Keymap; 2] = [Keymap::Numpad, Keymap::Wasd];
    pub fn label(self) -> &'static str {
        match self {
            Keymap::Numpad => "Numpad",
            Keymap::Wasd => "WASD",
        }
    }
}

impl Default for Bindings {
    fn default() -> Self {
        Self::preset(Keymap::Numpad)
    }
}

impl Bindings {
    /// The layout these bindings match exactly, if they are a preset.
    pub fn keymap(&self) -> Option<Keymap> {
        Keymap::ALL.into_iter().find(|&k| *self == Self::preset(k))
    }

    pub fn preset(keymap: Keymap) -> Self {
        use Action::*;
        use Key::*;
        let plain = Modifiers::default();
        let key = |k| Chord::Key(k, plain);
        let ctrl = |k| {
            Chord::Key(
                k,
                Modifiers {
                    ctrl: true,
                    ..plain
                },
            )
        };
        let alt = |k| Chord::Key(k, Modifiers { alt: true, ..plain });
        let shift = |k| {
            Chord::Key(
                k,
                Modifiers {
                    shift: true,
                    ..plain
                },
            )
        };
        let pad = |b| Chord::Pad(b, None);
        let x = |b| Chord::Pad(b, Some(Button::West));
        let flying = match keymap {
            Keymap::Numpad => [
                (ToggleInput, key(NumDecimal)),
                (DecreaseFov, key(NumSubtract)),
                (IncreaseFov, key(NumAdd)),
                (ResetFov, key(NumMultiply)),
                (MoveLeft, key(Num(4))),
                (MoveRight, key(Num(6))),
                (MoveForward, key(Num(8))),
                (MoveBackward, key(Num(5))),
                (MoveUp, key(Num(7))),
                (MoveDown, key(Num(9))),
                (TiltLeft, key(Num(1))),
                (TiltRight, key(Num(3))),
                (ResetTilt, key(Num(2))),
                (QuarterRollLeft, alt(Num(1))),
                (QuarterRollRight, alt(Num(3))),
                (TogglePause, key(Num(0))),
            ],
            Keymap::Wasd => [
                (ToggleInput, key(Char('I'))),
                (DecreaseFov, key(Char('R'))),
                (IncreaseFov, key(Char('F'))),
                (ResetFov, key(Char('V'))),
                (MoveLeft, key(Char('A'))),
                (MoveRight, key(Char('D'))),
                (MoveForward, key(Char('W'))),
                (MoveBackward, key(Char('S'))),
                (MoveUp, key(Char('E'))),
                (MoveDown, key(Char('Q'))),
                (TiltLeft, key(Char('Z'))),
                (TiltRight, key(Char('C'))),
                (ResetTilt, key(Char('X'))),
                (QuarterRollLeft, alt(Char('Z'))),
                (QuarterRollRight, alt(Char('C'))),
                (TogglePause, key(Char('P'))),
            ],
        };
        // Compact keyboards often lack Insert, Home and the page keys.
        let toggles = match keymap {
            Keymap::Numpad => [
                (ToggleCamera, key(Insert)),
                (ToggleLock, key(Home)),
                (ToggleHud, key(Delete)),
                (SkipFrames, key(PageDown)),
                (FirstNode, ctrl(Home)),
                (LastNode, ctrl(End)),
                (NextNode, ctrl(PageDown)),
                (PreviousNode, ctrl(PageUp)),
                (ToggleSpeed, alt(End)),
                (DecreaseSpeed, alt(PageDown)),
                (IncreaseSpeed, alt(PageUp)),
            ],
            Keymap::Wasd => [
                (ToggleCamera, key(F(6))),
                (ToggleLock, key(Char('L'))),
                (ToggleHud, key(Char('H'))),
                (SkipFrames, key(Char('N'))),
                (FirstNode, ctrl(Char('1'))),
                (PreviousNode, ctrl(Char('2'))),
                (NextNode, ctrl(Char('3'))),
                (LastNode, ctrl(Char('4'))),
                (DecreaseSpeed, alt(Char('1'))),
                (IncreaseSpeed, alt(Char('2'))),
                (ToggleSpeed, alt(Char('3'))),
            ],
        };
        let mut bindings = Vec::from(toggles);
        bindings.extend(flying);
        bindings.extend([
            (TurnUp, key(Up)),
            (TurnDown, key(Down)),
            (TurnLeft, key(Left)),
            (TurnRight, key(Right)),
            (PlayPause, key(F(7))),
            (Stop, key(F(8))),
            (AddPath, key(F(4))),
            (DeletePath, ctrl(F(4))),
            (AddNode, key(F(10))),
            (ReplaceNode, ctrl(F(10))),
            (InsertBefore, alt(F(10))),
            (InsertAfter, shift(F(10))),
            (DeleteNode, ctrl(F(9))),
            (Earlier, alt(Left)),
            (Later, alt(Right)),
            (Save(Slot::One), ctrl(F(1))),
            (Save(Slot::Two), ctrl(F(2))),
            (Save(Slot::Three), ctrl(F(3))),
            (Recall(Slot::One), key(F(1))),
            (Recall(Slot::Two), key(F(2))),
            (Recall(Slot::Three), key(F(3))),
            (Faster, pad(Button::North)),
            (Slower, pad(Button::West)),
            (DecreaseFov, pad(Button::Up)),
            (IncreaseFov, pad(Button::Down)),
            (ResetFov, pad(Button::East)),
            (TiltLeft, pad(Button::Left)),
            (TiltRight, pad(Button::Right)),
            (AddNode, pad(Button::South)),
            (NextNode, pad(Button::R1)),
            (PreviousNode, pad(Button::L1)),
            (PlayPause, pad(Button::Start)),
            (Stop, pad(Button::Select)),
            (ToggleSpeed, x(Button::L3)),
            (DecreaseSpeed, x(Button::L1)),
            (IncreaseSpeed, x(Button::R1)),
            (MovePlayer, pad(Button::South)),
        ]);
        Self(bindings)
    }
}

pub type Actions = BTreeSet<Action>;

impl Bindings {
    /// Edges follow the physical key. Releasing Shift before F10 cannot add a second node.
    pub fn actions(&self, input: &Input, previous: &Input, device: Device) -> Actions {
        use Action::*;
        let mut result = Actions::new();
        for &(action, chord) in &self.0 {
            let hit = match chord {
                Chord::Key(key, mut modifiers) => {
                    if !input.keys.contains(&key)
                        || (!action.held() && previous.keys.contains(&key))
                    {
                        continue;
                    }
                    if modifiers != input.modifiers
                        && self
                            .0
                            .iter()
                            .any(|&(_, other)| other == Chord::Key(key, input.modifiers))
                    {
                        continue;
                    }
                    if action.continuous_camera() {
                        if device == Device::Gamepad {
                            continue;
                        }
                        modifiers.ctrl |= input.modifiers.ctrl;
                        modifiers.alt |= input.modifiers.alt;
                    } else if matches!(action, Earlier | Later) {
                        modifiers.shift |= input.modifiers.shift;
                    }
                    modifiers == input.modifiers
                }
                Chord::Pad(button, modifier) => {
                    let buttons = &input.gamepad.buttons;
                    if device == Device::KeyboardMouse
                        || !buttons.contains(&button)
                        || (!action.held() && previous.gamepad.buttons.contains(&button))
                    {
                        continue;
                    }
                    match modifier {
                        Some(m) => buttons.contains(&m),
                        None => !self.0.iter().any(|&(_, c)| {
                            matches!(c, Chord::Pad(b, Some(m)) if b == button && buttons.contains(&m))
                        }),
                    }
                }
            };
            if hit {
                result.insert(action);
            }
        }
        result
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Config {
    pub settings: Settings,
    pub bindings: Bindings,
}
