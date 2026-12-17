use {
    crate::address::Address,
    bytemuck::{AnyBitPattern, NoUninit},
    std::{fmt::Display, panic::Location},
};

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct SliceError {
    error_kind: SliceErrorKind,
    location: &'static Location<'static>,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub enum SliceErrorKind {
    OffsetOverflow,
    OutOfBounds,
    TypeConversion,
    RelI32,
}

impl SliceError {
    #[track_caller]
    pub(crate) fn new(error_kind: SliceErrorKind) -> Self {
        let file_location = std::panic::Location::caller();
        Self {
            error_kind,
            location: file_location,
        }
    }
}

impl std::error::Error for SliceError {}

impl Display for SliceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self.error_kind {
            SliceErrorKind::OffsetOverflow => "offset overflow",
            SliceErrorKind::OutOfBounds => "out of bounds access",
            SliceErrorKind::TypeConversion => "type conversion failed",
            SliceErrorKind::RelI32 => "relative offset outside i32 range",
        };
        write!(f, "{}:{}: {s}", self.location.file(), self.location.line(),)
    }
}

#[track_caller]
pub fn read_from_slice<T: AnyBitPattern>(array: &[u8], offset: u64) -> Result<T, SliceError> {
    let offset = offset as usize;
    let size = std::mem::size_of::<T>();
    let end = match offset.checked_add(size) {
        Some(end) => end,
        None => return Err(SliceError::new(SliceErrorKind::OffsetOverflow)),
    };
    let bytes = match array.get(offset..end) {
        Some(end) => end,
        None => return Err(SliceError::new(SliceErrorKind::OutOfBounds)),
    };
    Ok(bytemuck::pod_read_unaligned(bytes))
}

#[track_caller]
pub fn write_to_slice<T: NoUninit>(
    array: &mut [u8],
    offset: u64,
    value: impl TryInto<T>,
) -> Result<(), SliceError> {
    let offset = offset as usize;
    let value: T = match value.try_into() {
        Ok(val) => val,
        Err(_) => return Err(SliceError::new(SliceErrorKind::TypeConversion)),
    };
    let bytes = bytemuck::bytes_of(&value);
    let end = offset
        .checked_add(bytes.len())
        .ok_or(SliceError::new(SliceErrorKind::OffsetOverflow))?;
    array
        .get_mut(offset..end)
        .ok_or(SliceError::new(SliceErrorKind::OutOfBounds))?
        .copy_from_slice(bytes);
    Ok(())
}

#[track_caller]
fn rel_i32(target: u64, source: u64) -> Result<i32, SliceError> {
    let relative_offset = (target as i128) - (source as i128);
    match relative_offset.try_into() {
        Ok(offset) => Ok(offset),
        Err(_) => Err(SliceError::new(SliceErrorKind::RelI32)),
    }
}

#[track_caller]
pub fn write_rel_i32(
    asm: &mut [u8],
    location: impl Address,
    offset: u64,
    target: impl Address,
    bytes_to_next_instr: u64,
) -> Result<(), SliceError> {
    write_to_slice::<i32>(
        asm,
        offset,
        rel_i32(
            target.u64_address(),
            location.u64_address() + offset + bytes_to_next_instr,
        )?,
    )
}

#[track_caller]
pub fn get_hook_bytes(
    code_location: impl Address,
    hook_location: impl Address,
    original_instruction_size: u64,
) -> Result<Vec<u8>, SliceError> {
    let mut bytes = vec![0xe9, 0x00, 0x00, 0x00, 0x00];
    let nop_num = original_instruction_size.saturating_sub(5);
    let nops = vec![0x90; nop_num as usize];
    bytes.extend_from_slice(&nops);
    write_rel_i32(&mut bytes, hook_location, 1, code_location, 4)?;
    Ok(bytes)
}

#[macro_export]
#[allow(clippy::crate_in_macro_def)] // `crate` is the calling game crate
macro_rules! read_pointer_from_slice {
    ($bytes:ident, $offset:expr) => {
        $crate::address::Pointer::new(
            $crate::slice_ops::read_from_slice::<u64>(&$bytes, $offset)?,
            Some(crate::mem::crate_game()),
        )
    };
}
