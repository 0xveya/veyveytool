//! The shared buffer's fixed layout. Every field is little-endian and 4-byte
//! aligned; offsets never change within a [`VERSION`].
//!
//! ```text
//! 0      header (HEADER_SIZE bytes)
//! 256    input block, written by the DLL every present (INPUT_SIZE bytes)
//! 512    slot 0 (slot_size bytes): slot header (SLOT_HEADER_SIZE) + records
//! 512+S  slot 1
//! ```
//!
//! The overlay DLL owns the buffer: it fills in the header when it loads and
//! afterwards only writes its own status fields. The app writes a frame into
//! the slot that is not active (sequence odd while writing, even when done),
//! then points [`header::ACTIVE`] at it. The DLL copies the active slot and
//! keeps it only when the sequence was even and unchanged across the copy, so
//! it never draws a half-written frame.

/// `b"VVOVRLY\x01"`.
pub const MAGIC: u64 = u64::from_le_bytes(*b"VVOVRLY\x01");
pub const VERSION: u32 = 1;
pub const HEADER_SIZE: usize = 256;
pub const INPUT_OFFSET: usize = HEADER_SIZE;
pub const INPUT_SIZE: usize = 256;
pub const SLOTS_OFFSET: usize = INPUT_OFFSET + INPUT_SIZE;
pub const SLOT_COUNT: usize = 2;
pub const SLOT_HEADER_SIZE: usize = 160;
/// Slot size used by the bundled DLL (header included).
pub const DEFAULT_SLOT_SIZE: usize = 128 * 1024;
pub const BUFFER_SIZE: usize = SLOTS_OFFSET + SLOT_COUNT * DEFAULT_SLOT_SIZE;
/// Largest slot a reader accepts, whatever the header says.
pub const MAX_SLOT_SIZE: usize = 16 * 1024 * 1024;
/// The DLL exports the buffer under this name (a `#[no_mangle] static`).
pub const EXPORT_NAME: &str = "VEYVEYTOOL_OVERLAY";
/// [`header::ACTIVE`] before the first frame and after `clear`.
pub const NO_SLOT: u32 = u32::MAX;

/// Byte offsets in the buffer header.
pub mod header {
    /// u64 [`super::MAGIC`], written last by the DLL once the header is valid.
    pub const MAGIC: usize = 0;
    /// u32 [`super::VERSION`].
    pub const VERSION: usize = 8;
    /// u32, [`super::HEADER_SIZE`].
    pub const HEADER_SIZE: usize = 12;
    /// u32, bytes per slot including its header.
    pub const SLOT_SIZE: usize = 16;
    /// u32, [`super::SLOT_COUNT`].
    pub const SLOT_COUNT: usize = 20;
    /// u32 written by the app: the slot holding the newest frame, or
    /// [`super::NO_SLOT`].
    pub const ACTIVE: usize = 24;
    /// u32 flags written by the app: `CONTROL_*`.
    pub const CONTROL: usize = 28;
    /// u32 written by the DLL: presents it has seen (wraps).
    pub const DLL_FRAMES: usize = 32;
    /// u32 written by the DLL: a [`super::Backend`].
    pub const DLL_BACKEND: usize = 36;
    /// f32 × 2 written by the DLL: the game's back buffer size in pixels.
    pub const DISPLAY: usize = 40;
    /// u32 written by the DLL: a [`super::DllState`].
    pub const DLL_STATE: usize = 48;
    /// u32 written by the DLL: primitives drawn in the last present.
    pub const DLL_DRAWN: usize = 52;
    /// u32, [`super::SLOTS_OFFSET`].
    pub const SLOTS_OFFSET: usize = 56;
    /// u32 the app counts up at least once every [`super::BEAT_MS`] while it
    /// blocks input.
    pub const BEAT: usize = 60;
    /// Last non-empty frame drawn, identified by its publisher.
    pub const DRAWN_TAG: usize = 64;
    /// u32 written by the app: a key to listen for, as a Windows virtual key
    /// with `WATCH_*` flags; 0 for none.
    pub const WATCH: usize = 68;
    /// u32 the DLL counts up whenever that key goes down in the game.
    pub const PRESSES: usize = 72;
    /// u32 the DLL counts up for every character typed while the keyboard is
    /// blocked.
    pub const TYPED: usize = 76;
    /// u32 × [`super::TYPED_KEPT`], the last of these characters. The one that
    /// made the count `n` is at `(n - 1) % TYPED_KEPT`.
    pub const TYPED_TEXT: usize = 80;
}

/// How many characters are kept for the app to read.
pub const TYPED_KEPT: usize = 16;

/// Byte offsets in the input block (DLL → app, sequence-locked like a slot).
pub mod input {
    /// u32 sequence: odd while the DLL writes the block.
    pub const SEQ: usize = 0;
    /// u32 present counter of the sample.
    pub const FRAME: usize = 4;
    /// i64 QueryPerformanceCounter when sampled.
    pub const QPC: usize = 8;
    /// i64 QueryPerformanceFrequency.
    pub const QPC_FREQUENCY: usize = 16;
    /// u32 `INPUT_*` flags.
    pub const FLAGS: usize = 24;
    /// u32 mouse buttons: bit 0 left, 1 right, 2 middle, 3 X1, 4 X2.
    pub const MOUSE_BUTTONS: usize = 28;
    /// i32 × 2 mouse movement since the previous sample (counts or pixels,
    /// see `INPUT_MOUSE_RAW`).
    pub const MOUSE_DELTA: usize = 32;
    /// f32 × 2 vertical and horizontal wheel notches since the previous sample.
    pub const WHEEL: usize = 40;
    /// 32 bytes: one bit per Windows virtual key (`vk / 8`, bit `vk % 8`).
    pub const KEYS: usize = 48;
    /// u16 XInput buttons, then u8 left and right trigger.
    pub const PAD_BUTTONS: usize = 80;
    pub const PAD_TRIGGERS: usize = 82;
    /// i16 × 4: left x/y, right x/y.
    pub const PAD_STICKS: usize = 84;
    /// f32 × 2 cursor position in the game window's client area, in pixels of
    /// its picture with `INPUT_POINTER`.
    pub const CURSOR: usize = 92;
    /// u32 XInput user index of the pad (0–3).
    pub const PAD_INDEX: usize = 100;
}

/// The game window is the foreground window.
pub const INPUT_FOREGROUND: u32 = 1;
/// An XInput pad is connected and the `PAD_*` fields are valid.
pub const INPUT_PAD: u32 = 2;
/// Keyboard, mouse buttons and pad were sampled (`CONTROL_SAMPLE_INPUT` set).
pub const INPUT_SAMPLED: u32 = 4;
/// The mouse delta came from raw input (`WM_INPUT`) counts; otherwise it is
/// the cursor's movement in pixels.
pub const INPUT_MOUSE_RAW: u32 = 8;
/// The system shows its own pointer over the game, which goes where the
/// player moves it.
pub const INPUT_POINTER: u32 = 16;

/// Byte offsets in a slot header.
pub mod slot {
    /// u32 sequence: odd while the app writes the slot.
    pub const SEQ: usize = 0;
    /// u32 bytes of records after the slot header.
    pub const LEN: usize = 4;
    /// u32 number of records.
    pub const COUNT: usize = 8;
    /// u32, reserved (0).
    pub const FLAGS: usize = 12;
    /// u32 milliseconds the DLL keeps showing the frame without a newer one;
    /// 0 = until replaced. Keeps stale drawings away when the app goes away.
    pub const TTL_MS: usize = 16;
    /// u32 [`super::CameraKind`].
    pub const CAMERA: usize = 20;
    /// Optional acknowledgement requested by the publisher.
    pub const TAG: usize = 24;
    /// f32 × 16 row-major view-projection ([`super::CameraKind::Matrix`]).
    pub const VIEW_PROJ: usize = 32;
    /// u64 start of the remote camera's pointer chain ([`super::CameraKind::Remote`]).
    /// The camera struct is `p = base; for each offset: p = read_u64(p) + offset`.
    pub const REMOTE_BASE: usize = 96;
    /// i32 × 4 chain offsets.
    pub const REMOTE_OFFSETS: usize = 104;
    /// u32 number of chain offsets used (0–4).
    pub const REMOTE_OFFSET_COUNT: usize = 120;
    /// u32 offset of the camera matrix (four f32 × 4 rows: right, up,
    /// forward, position) in the camera struct.
    pub const REMOTE_MATRIX: usize = 124;
    /// i32 offset of the f32 vertical field of view in the camera struct, or -1.
    pub const REMOTE_FOV: usize = 128;
    /// f32 near plane.
    pub const NEAR: usize = 132;
    /// f32 far plane (may be infinite).
    pub const FAR: usize = 136;
    /// f32 vertical field of view when `REMOTE_FOV` is -1, radians.
    pub const FOV: usize = 140;
    /// u32 [`super::REMOTE_FOV_DEGREES`] and future flags.
    pub const REMOTE_FLAGS: usize = 144;
}

/// Unhook and unload the DLL.
pub const CONTROL_EJECT: u32 = 1;
/// Keep the keyboard from the game: window messages, DirectInput and the key
/// states Windows tells.
pub const CONTROL_BLOCK_KEYBOARD: u32 = 2;
/// Keep the mouse from the game, the same way.
pub const CONTROL_BLOCK_MOUSE: u32 = 4;
/// Keep gamepads from the game: XInput and DirectInput.
pub const CONTROL_BLOCK_GAMEPAD: u32 = 8;
pub const CONTROL_BLOCK_ALL: u32 =
    CONTROL_BLOCK_KEYBOARD | CONTROL_BLOCK_MOUSE | CONTROL_BLOCK_GAMEPAD;
/// Without a new [`header::BEAT`] for this long, the game gets its input back:
/// the app crashed or was closed.
pub const BEAT_MS: u64 = 2000;
/// Sample keyboard (all 256 virtual keys), mouse buttons and the XInput pad
/// every present. Off by default because polling costs time each frame.
pub const CONTROL_SAMPLE_INPUT: u32 = 16;
/// Show the system's own pointer over the game while the mouse is blocked, and
/// let it go anywhere.
pub const CONTROL_POINTER: u32 = 32;

/// Flags of a watched key: what has to be held with it, and nothing else.
pub const WATCH_CONTROL: u32 = 0x100;
pub const WATCH_SHIFT: u32 = 0x200;
pub const WATCH_ALT: u32 = 0x400;
pub const WATCH_SUPER: u32 = 0x800;
/// It doesn't matter what else is held, as for a key that is one of those.
pub const WATCH_ALONE: u32 = 0x1000;
/// The remote field of view is in degrees instead of radians.
pub const REMOTE_FOV_DEGREES: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum CameraKind {
    /// Screen-space primitives only; world primitives are skipped.
    None = 0,
    /// The slot carries a view-projection matrix computed by the app.
    Matrix = 1,
    /// The DLL reads the camera from game memory every frame, so world
    /// drawings stay glued to the scene however fast the camera moves.
    Remote = 2,
}

impl CameraKind {
    pub fn from_u32(v: u32) -> Option<Self> {
        Some(match v {
            0 => Self::None,
            1 => Self::Matrix,
            2 => Self::Remote,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Unknown,
    Dx11,
    Dx12,
}

impl Backend {
    pub fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::Dx11,
            2 => Self::Dx12,
            _ => Self::Unknown,
        }
    }

    pub fn to_u32(self) -> u32 {
        match self {
            Self::Unknown => 0,
            Self::Dx11 => 1,
            Self::Dx12 => 2,
        }
    }
}

/// What the DLL did with the last frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DllState {
    /// Nothing to draw.
    Idle,
    Drawing,
    /// The active frame failed validation and is not drawn.
    Invalid,
    /// The frame outlived its TTL.
    Expired,
    Unknown(u32),
}

impl DllState {
    pub fn from_u32(v: u32) -> Self {
        match v {
            0 => Self::Idle,
            1 => Self::Drawing,
            2 => Self::Invalid,
            3 => Self::Expired,
            other => Self::Unknown(other),
        }
    }

    pub fn to_u32(self) -> u32 {
        match self {
            Self::Idle => 0,
            Self::Drawing => 1,
            Self::Invalid => 2,
            Self::Expired => 3,
            Self::Unknown(v) => v,
        }
    }
}

/// Record kinds. A record is `u16 kind, u16 size` (size in bytes including
/// these four, a multiple of 4) followed by the payload below; all payload
/// fields are 4 bytes (u32 or f32).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum Kind {
    /// color, thickness, a[2], b[2]
    Line = 1,
    /// color, thickness, a[3], b[3]
    Line3 = 2,
    /// color, thickness, flags, n, n × [2]
    Polyline = 3,
    /// color, thickness, flags, n, n × [3]
    Polyline3 = 4,
    /// color, thickness, flags, segments, center[2], radius
    Circle = 5,
    /// color, thickness, segments, center[3], radius
    Sphere3 = 6,
    /// color, thickness, flags, rounding, min[2], max[2]
    Rect = 7,
    /// color, thickness, 8 × [3] corners (near face 0..4, far face 4..8)
    Box3 = 8,
    /// color, size, flags, pos[2], len, UTF-8 bytes
    Text = 9,
    /// color, size, flags, pos[3], len, UTF-8 bytes
    Text3 = 10,
    /// color, radius (pixels), pos[3]
    Point3 = 11,
}

impl Kind {
    pub fn from_u16(v: u16) -> Option<Self> {
        Some(match v {
            1 => Self::Line,
            2 => Self::Line3,
            3 => Self::Polyline,
            4 => Self::Polyline3,
            5 => Self::Circle,
            6 => Self::Sphere3,
            7 => Self::Rect,
            8 => Self::Box3,
            9 => Self::Text,
            10 => Self::Text3,
            11 => Self::Point3,
            _ => return None,
        })
    }
}

/// Primitive flags.
pub const FILLED: u32 = 1;
pub const CLOSED: u32 = 2;
/// Text is centered on its position instead of starting there.
pub const CENTERED: u32 = 4;
/// Text ends at its position instead of starting there.
pub const RIGHT: u32 = 8;
/// Text has no shadow, for text on something drawn under it.
pub const PLAIN: u32 = 16;

/// Largest record, from its 16-bit size field (rounded down to 4).
pub const MAX_RECORD: usize = 0xfffc;
/// Longest text the writer keeps (bytes).
pub const MAX_TEXT: usize = 1024;
pub const MAX_SEGMENTS: u32 = 256;

/// The header the DLL writes when it loads, magic included. Write the bytes
/// after the magic first and the magic last, so a reader never sees a
/// half-initialized header with a valid magic.
pub fn header_image(slot_size: usize) -> [u8; HEADER_SIZE] {
    let mut b = [0u8; HEADER_SIZE];
    let mut put = |at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
    put(header::MAGIC, &MAGIC.to_le_bytes());
    put(header::VERSION, &VERSION.to_le_bytes());
    put(header::HEADER_SIZE, &(HEADER_SIZE as u32).to_le_bytes());
    put(header::SLOT_SIZE, &(slot_size as u32).to_le_bytes());
    put(header::SLOT_COUNT, &(SLOT_COUNT as u32).to_le_bytes());
    put(header::ACTIVE, &NO_SLOT.to_le_bytes());
    put(header::SLOTS_OFFSET, &(SLOTS_OFFSET as u32).to_le_bytes());
    b
}
