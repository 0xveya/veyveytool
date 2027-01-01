//! The app side: publishing frames into the game's buffer.
use crate::frame::Frame;
use crate::input::InputState;
use crate::protocol::{self as p, Backend, DllState, header, slot};
use std::io::{Error, ErrorKind, Result};

/// Access to the game's memory, e.g. through `veyveytool-memory`.
pub trait RemoteMemory {
    fn read(&self, address: u64, buf: &mut [u8]) -> Result<()>;
    fn write(&self, address: u64, bytes: &[u8]) -> Result<()>;
}

impl<T: RemoteMemory + ?Sized> RemoteMemory for &T {
    fn read(&self, address: u64, buf: &mut [u8]) -> Result<()> {
        (**self).read(address, buf)
    }
    fn write(&self, address: u64, bytes: &[u8]) -> Result<()> {
        (**self).write(address, bytes)
    }
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// What the DLL reports about itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Status {
    /// Presents seen so far (wraps); unchanged over time = not rendering.
    pub frames: u32,
    pub backend: Backend,
    /// Back buffer size in pixels.
    pub display: [f32; 2],
    pub state: DllState,
    /// Primitives drawn in the last present.
    pub drawn: u32,
    pub drawn_tag: u32,
    pub control: u32,
    /// How often the watched key was pressed (wraps).
    pub presses: u32,
    pub typed: Typed,
}

/// The last characters typed while the keyboard was blocked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Typed {
    /// How many there were (wraps).
    pub count: u32,
    pub last: [u32; p::TYPED_KEPT],
}

impl Typed {
    /// What came after the first `before`, as far as it's kept.
    pub fn since(&self, before: u32) -> String {
        let kept = p::TYPED_KEPT as u32;
        let new = self.count.wrapping_sub(before).min(kept);
        (0..new)
            .map(|back| self.count.wrapping_sub(new - back) % kept)
            .filter_map(|at| char::from_u32(self.last[at as usize]))
            .filter(|c| !c.is_control())
            .collect()
    }
}

/// A connection to one overlay buffer in the game.
pub struct Overlay<M: RemoteMemory> {
    memory: M,
    base: u64,
    slot_size: usize,
    slots: usize,
    active: Option<u32>,
    seq: [u32; 2],
    control: u32,
    beat: u32,
    watched: u32,
}

fn invalid(message: &str) -> Error {
    Error::new(ErrorKind::InvalidData, message.to_owned())
}

impl<M: RemoteMemory> Overlay<M> {
    /// Check the header at `base` (the DLL's exported buffer) and pick up
    /// where an earlier connection left off.
    pub fn connect(memory: M, base: u64) -> Result<Self> {
        let mut head = [0u8; p::HEADER_SIZE];
        memory.read(base, &mut head)?;
        if u64::from_le_bytes(head[..8].try_into().unwrap()) != p::MAGIC {
            return Err(invalid("no overlay buffer at this address (yet)"));
        }
        if u32_at(&head, header::VERSION) != p::VERSION {
            return Err(invalid(
                "the overlay DLL speaks a different protocol version",
            ));
        }
        let slot_size = u32_at(&head, header::SLOT_SIZE) as usize;
        let slots = u32_at(&head, header::SLOTS_OFFSET) as usize;
        if u32_at(&head, header::SLOT_COUNT) as usize != p::SLOT_COUNT
            || !(p::SLOT_HEADER_SIZE + 64..=p::MAX_SLOT_SIZE).contains(&slot_size)
            || slots < p::HEADER_SIZE
        {
            return Err(invalid("overlay buffer header is malformed"));
        }
        let active = u32_at(&head, header::ACTIVE);
        let mut seq = [0u32; 2];
        for (i, s) in seq.iter_mut().enumerate() {
            let mut b = [0u8; 4];
            memory.read(base + (slots + i * slot_size) as u64, &mut b)?;
            *s = u32::from_le_bytes(b);
        }
        Ok(Self {
            memory,
            base,
            slot_size,
            slots,
            active: ((active as usize) < p::SLOT_COUNT).then_some(active),
            seq,
            control: u32_at(&head, header::CONTROL),
            beat: u32_at(&head, header::BEAT),
            watched: u32_at(&head, header::WATCH),
        })
    }

    pub fn base(&self) -> u64 {
        self.base
    }

    /// Largest frame (records) that fits a slot, in bytes.
    pub fn capacity(&self) -> usize {
        self.slot_size - p::SLOT_HEADER_SIZE
    }

    fn slot_address(&self, slot: usize) -> u64 {
        self.base + (self.slots + slot * self.slot_size) as u64
    }

    /// Replace what the DLL draws with `frame`.
    pub fn publish(&mut self, frame: &Frame) -> Result<()> {
        let image = frame.encode();
        if image.len() > self.slot_size {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                format!(
                    "frame needs {} bytes, the overlay holds {}",
                    image.len(),
                    self.slot_size
                ),
            ));
        }
        let slot = match self.active {
            Some(0) => 1,
            _ => 0,
        };
        let address = self.slot_address(slot);
        // Odd while writing, even when complete: the DLL only keeps a copy
        // whose sequence was even and unchanged across the copy.
        let odd = self.seq[slot] | 1;
        self.memory
            .write(address + slot::SEQ as u64, &odd.to_le_bytes())?;
        self.memory.write(address + 4, &image[4..])?;
        let even = odd.wrapping_add(1);
        self.memory
            .write(address + slot::SEQ as u64, &even.to_le_bytes())?;
        self.seq[slot] = even;
        self.memory.write(
            self.base + header::ACTIVE as u64,
            &(slot as u32).to_le_bytes(),
        )?;
        self.active = Some(slot as u32);
        Ok(())
    }

    /// Draw nothing.
    pub fn clear(&mut self) -> Result<()> {
        self.memory
            .write(self.base + header::ACTIVE as u64, &p::NO_SLOT.to_le_bytes())?;
        self.active = None;
        Ok(())
    }

    pub fn status(&self) -> Result<Status> {
        let mut head = [0u8; p::HEADER_SIZE];
        self.memory.read(self.base, &mut head)?;
        Ok(Status {
            frames: u32_at(&head, header::DLL_FRAMES),
            backend: Backend::from_u32(u32_at(&head, header::DLL_BACKEND)),
            display: [
                f32::from_bits(u32_at(&head, header::DISPLAY)),
                f32::from_bits(u32_at(&head, header::DISPLAY + 4)),
            ],
            state: DllState::from_u32(u32_at(&head, header::DLL_STATE)),
            drawn: u32_at(&head, header::DLL_DRAWN),
            drawn_tag: u32_at(&head, header::DRAWN_TAG),
            control: u32_at(&head, header::CONTROL),
            presses: u32_at(&head, header::PRESSES),
            typed: Typed {
                count: u32_at(&head, header::TYPED),
                last: std::array::from_fn(|at| u32_at(&head, header::TYPED_TEXT + at * 4)),
            },
        })
    }

    /// Listen for this key in the game, a Windows virtual key with `WATCH_*`
    /// flags, or for none with 0. [`Status::presses`] counts it.
    pub fn watch(&mut self, key: u32) -> Result<()> {
        (self.memory).write(self.base + header::WATCH as u64, &key.to_le_bytes())?;
        self.watched = key;
        Ok(())
    }

    pub fn watched(&self) -> u32 {
        self.watched
    }

    /// Set the `CONTROL_*` flags (input blocking, sampling, eject). Blocking
    /// lasts as long as [`Self::beat`] is called.
    pub fn set_control(&mut self, control: u32) -> Result<()> {
        self.memory
            .write(self.base + header::CONTROL as u64, &control.to_le_bytes())?;
        self.control = control;
        Ok(())
    }

    /// Tell the DLL that the app is still there, so that blocked input stays
    /// blocked.
    pub fn beat(&mut self) -> Result<()> {
        self.beat = self.beat.wrapping_add(1);
        (self.memory).write(self.base + header::BEAT as u64, &self.beat.to_le_bytes())
    }

    pub fn control(&self) -> u32 {
        self.control
    }

    /// Turn some `CONTROL_*` flags on or off, keeping the others.
    pub fn update_control(&mut self, flags: u32, on: bool) -> Result<()> {
        let control = if on {
            self.control | flags
        } else {
            self.control & !flags
        };
        self.set_control(control)
    }

    /// Unhook and unload the DLL at its next present. The connection is
    /// useless afterwards.
    pub fn eject(&mut self) -> Result<()> {
        self.set_control(self.control | p::CONTROL_EJECT)
    }

    /// The newest input sample, or `None` while the DLL has not written one.
    pub fn input(&self) -> Result<Option<InputState>> {
        let at = self.base + p::INPUT_OFFSET as u64;
        let mut error = None;
        let state =
            InputState::read_with(
                |offset, buf| match self.memory.read(at + offset as u64, buf) {
                    Ok(()) => true,
                    Err(e) => {
                        error = Some(e);
                        false
                    }
                },
            );
        match error {
            Some(e) => Err(e),
            None => Ok(state),
        }
    }
}
