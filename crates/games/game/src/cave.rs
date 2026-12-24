//! Checks for code cave layouts.

use {
    std::fmt::Debug,
    strum::IntoEnumIterator,
    veyveytool_memory::sys::{
        CUSTOM_CODE_MAX, REMOTE_CALL_FLAG, REMOTE_CALL_TAIL, overlay_loader_len, trampoline_len,
    },
};

/// The bytes a slot occupies: `before` bytes in front of its offset and
/// `size` bytes from it.
#[derive(Clone, Copy, Debug)]
pub struct Extent {
    pub before: u64,
    pub size: u64,
}

/// A slot of `size` bytes: data, or a hook copied there.
pub const fn bytes(size: u64) -> Extent {
    Extent { before: 0, size }
}

/// A slot a `T` is written to.
pub const fn value<T>() -> Extent {
    bytes(size_of::<T>() as u64)
}

/// A slot remote calls run from with up to `code` bytes of code, plus the
/// running flag before it and the completion tail after it.
pub const fn remote_code(code: u64) -> Extent {
    Extent {
        before: REMOTE_CALL_FLAG,
        size: code + REMOTE_CALL_TAIL,
    }
}

/// The `CustomFunction` slot: custom calls and practice calls.
pub const fn custom_function() -> Extent {
    remote_code(CUSTOM_CODE_MAX)
}

/// The `DllInjectCode` slot: the overlay loader stub.
pub fn overlay_loader() -> Extent {
    remote_code(overlay_loader_len())
}

/// The `RunThreadAsm` slot: the trampoline and its flag byte in front.
pub fn trampoline() -> Extent {
    Extent {
        before: REMOTE_CALL_FLAG,
        size: trampoline_len(),
    }
}

/// Panics unless `layout` sizes every slot of `E` exactly once and no two
/// slots' extents overlap.
///
/// `offset` maps a slot to its offset in the cave. Game crates call this from
/// a test, so a new slot without a size fails too.
pub fn assert_layout<E>(limit: u64, layout: &[(E, Extent)], offset: impl Fn(E) -> u64)
where
    E: IntoEnumIterator + Copy + Debug,
{
    for slot in E::iter() {
        let at = offset(slot);
        let sized = layout.iter().filter(|&&(s, _)| offset(s) == at).count();
        assert_eq!(sized, 1, "{slot:?} needs exactly one size, has {sized}");
    }
    let mut spans: Vec<_> = layout
        .iter()
        .map(|&(slot, extent)| {
            let at = offset(slot);
            let start = at
                .checked_sub(extent.before)
                .unwrap_or_else(|| panic!("{slot:?} starts before the cave"));
            let end = at.checked_add(extent.size).expect("slot end overflow");
            assert!(
                end <= limit,
                "{slot:?} ends at {end:#x}, past the reserved {limit:#x} bytes"
            );
            (start, end, slot)
        })
        .collect();
    spans.sort_unstable_by_key(|&(start, ..)| start);
    for pair in spans.windows(2) {
        let ((_, end, first), (start, _, next)) = (pair[0], pair[1]);
        assert!(
            end <= start,
            "{first:?} (to {end:#x}) runs into {next:?} (from {start:#x})"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, strum::EnumIter)]
    enum Cave {
        A = 0x0,
        B = 0x10,
    }

    #[test]
    fn fitting_slots_pass() {
        assert_layout(
            0x20,
            &[(Cave::A, bytes(0x10)), (Cave::B, bytes(0x8))],
            |s| s as u64,
        );
    }

    #[test]
    #[should_panic(expected = "runs into")]
    fn overlapping_slots_fail() {
        assert_layout(
            0x20,
            &[(Cave::A, bytes(0x11)), (Cave::B, bytes(0x8))],
            |s| s as u64,
        );
    }

    #[test]
    #[should_panic(expected = "runs into")]
    fn a_flag_byte_in_front_counts() {
        assert_layout(
            0x20,
            &[(Cave::A, bytes(0x10)), (Cave::B, remote_code(0))],
            |s| s as u64,
        );
    }

    #[test]
    #[should_panic(expected = "needs exactly one size")]
    fn missing_slots_fail() {
        assert_layout(0x20, &[(Cave::A, bytes(0x10))], |s| s as u64);
    }
}
