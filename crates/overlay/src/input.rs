//! The DLL → app input block: what the game window sees each present.
use crate::protocol::{self as p, input};

/// The first connected XInput pad.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pad {
    /// XInput user index (0–3).
    pub index: u32,
    /// `XINPUT_GAMEPAD_*` button bits.
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub left_stick: [i16; 2],
    pub right_stick: [i16; 2],
}

/// One input sample, taken by the overlay DLL on the game's render thread
/// once per present.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InputState {
    /// Present counter when sampled.
    pub frame: u32,
    pub qpc: i64,
    pub qpc_frequency: i64,
    pub flags: u32,
    /// Bit 0 left, 1 right, 2 middle, 3 X1, 4 X2.
    pub mouse_buttons: u32,
    /// Movement since the previous sample: raw input counts when
    /// [`p::INPUT_MOUSE_RAW`] is set, otherwise cursor pixels.
    pub mouse_delta: [i32; 2],
    /// Vertical and horizontal wheel notches since the previous sample.
    pub wheel: [f32; 2],
    /// One bit per Windows virtual key.
    pub keys: [u8; 32],
    pub pad: Option<Pad>,
    /// Cursor in client-area pixels.
    pub cursor: [f32; 2],
}

impl InputState {
    pub fn foreground(&self) -> bool {
        self.flags & p::INPUT_FOREGROUND != 0
    }

    /// Keys, buttons and pad were sampled (the app asked for it).
    pub fn sampled(&self) -> bool {
        self.flags & p::INPUT_SAMPLED != 0
    }

    pub fn key(&self, vk: u8) -> bool {
        self.keys[vk as usize / 8] & (1 << (vk % 8)) != 0
    }

    pub fn set_key(&mut self, vk: u8, down: bool) {
        let bit = 1 << (vk % 8);
        if down {
            self.keys[vk as usize / 8] |= bit;
        } else {
            self.keys[vk as usize / 8] &= !bit;
        }
    }

    /// Seconds between two samples, from their QPC stamps.
    pub fn seconds_since(&self, earlier: &Self) -> Option<f64> {
        (self.qpc_frequency > 0)
            .then(|| (self.qpc - earlier.qpc) as f64 / self.qpc_frequency as f64)
    }

    /// The block's bytes, sequence field 0.
    pub fn encode(&self) -> [u8; p::INPUT_SIZE] {
        let mut b = [0u8; p::INPUT_SIZE];
        let mut put = |at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
        put(input::FRAME, &self.frame.to_le_bytes());
        put(input::QPC, &self.qpc.to_le_bytes());
        put(input::QPC_FREQUENCY, &self.qpc_frequency.to_le_bytes());
        let flags =
            (self.flags & !p::INPUT_PAD) | if self.pad.is_some() { p::INPUT_PAD } else { 0 };
        put(input::FLAGS, &flags.to_le_bytes());
        put(input::MOUSE_BUTTONS, &self.mouse_buttons.to_le_bytes());
        put(input::MOUSE_DELTA, &self.mouse_delta[0].to_le_bytes());
        put(input::MOUSE_DELTA + 4, &self.mouse_delta[1].to_le_bytes());
        put(input::WHEEL, &self.wheel[0].to_le_bytes());
        put(input::WHEEL + 4, &self.wheel[1].to_le_bytes());
        put(input::KEYS, &self.keys);
        let pad = self.pad.unwrap_or_default();
        put(input::PAD_BUTTONS, &pad.buttons.to_le_bytes());
        put(input::PAD_TRIGGERS, &[pad.left_trigger, pad.right_trigger]);
        for (i, v) in [
            pad.left_stick[0],
            pad.left_stick[1],
            pad.right_stick[0],
            pad.right_stick[1],
        ]
        .iter()
        .enumerate()
        {
            put(input::PAD_STICKS + i * 2, &v.to_le_bytes());
        }
        put(input::CURSOR, &self.cursor[0].to_le_bytes());
        put(input::CURSOR + 4, &self.cursor[1].to_le_bytes());
        put(input::PAD_INDEX, &pad.index.to_le_bytes());
        b
    }

    pub fn decode(b: &[u8; p::INPUT_SIZE]) -> Self {
        let u32_at = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        let i64_at = |at: usize| i64::from_le_bytes(b[at..at + 8].try_into().unwrap());
        let i16_at = |at: usize| i16::from_le_bytes([b[at], b[at + 1]]);
        let flags = u32_at(input::FLAGS);
        let mut keys = [0u8; 32];
        keys.copy_from_slice(&b[input::KEYS..input::KEYS + 32]);
        Self {
            frame: u32_at(input::FRAME),
            qpc: i64_at(input::QPC),
            qpc_frequency: i64_at(input::QPC_FREQUENCY),
            flags,
            mouse_buttons: u32_at(input::MOUSE_BUTTONS),
            mouse_delta: [
                u32_at(input::MOUSE_DELTA) as i32,
                u32_at(input::MOUSE_DELTA + 4) as i32,
            ],
            wheel: [
                f32::from_bits(u32_at(input::WHEEL)),
                f32::from_bits(u32_at(input::WHEEL + 4)),
            ],
            keys,
            pad: (flags & p::INPUT_PAD != 0).then(|| Pad {
                index: u32_at(input::PAD_INDEX),
                buttons: u16::from_le_bytes([b[input::PAD_BUTTONS], b[input::PAD_BUTTONS + 1]]),
                left_trigger: b[input::PAD_TRIGGERS],
                right_trigger: b[input::PAD_TRIGGERS + 1],
                left_stick: [i16_at(input::PAD_STICKS), i16_at(input::PAD_STICKS + 2)],
                right_stick: [i16_at(input::PAD_STICKS + 4), i16_at(input::PAD_STICKS + 6)],
            }),
            cursor: [
                f32::from_bits(u32_at(input::CURSOR)),
                f32::from_bits(u32_at(input::CURSOR + 4)),
            ],
        }
    }

    /// Read the block torn-read safely: `read(offset_in_block, buf)` copies
    /// bytes of the block. Retries a few times while the DLL is writing.
    pub fn read_with(mut read: impl FnMut(usize, &mut [u8]) -> bool) -> Option<Self> {
        for _ in 0..8 {
            let mut b = [0u8; p::INPUT_SIZE];
            if !read(0, &mut b) {
                return None;
            }
            let before = u32::from_le_bytes(b[input::SEQ..input::SEQ + 4].try_into().unwrap());
            let mut after = [0u8; 4];
            if !read(input::SEQ, &mut after) {
                return None;
            }
            if before % 2 == 0 && before != 0 && u32::from_le_bytes(after) == before {
                return Some(Self::decode(&b));
            }
            std::thread::yield_now();
        }
        None
    }
}

/// The DLL side: publish a sample into a block with the sequence protocol.
/// `write(offset, bytes)` must use volatile writes with a release fence
/// before each call. `seq` is the writer's running counter.
pub fn write_input(seq: &mut u32, state: &InputState, mut write: impl FnMut(usize, &[u8])) {
    let odd = *seq | 1;
    write(input::SEQ, &odd.to_le_bytes());
    let bytes = state.encode();
    write(4, &bytes[4..]);
    *seq = odd.wrapping_add(1).max(2);
    write(input::SEQ, &seq.to_le_bytes());
}
