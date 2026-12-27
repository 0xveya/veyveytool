mod allocate;
pub mod call;
pub mod import_macro;
mod late;
pub mod pid;
mod swap;
pub mod sys_error;

use veyveytool_memory::asm::AsmFunction;
pub use {
    allocate::allocate,
    late::{ensure_no_late_call, may_have_run},
    pid::*,
    swap::{Swap, jumps_to, swap_code, swap_in_hook, swap_out_hook},
};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as os;

#[cfg(windows)]
mod win;
#[cfg(windows)]
use win as os;

use {
    crate::{
        address::{Address, Pointer},
        attached::is_32,
        slice_ops::get_hook_bytes,
        sys::sys_error::SysResult,
    },
    veyveytool_memory::asm::AsmFolder,
};
pub use {
    bytemuck::{AnyBitPattern, NoUninit},
    os::spawn_thread_join,
};

thread_local! {
    static REMOTE_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Remote read calls (syscalls) this thread has made; for benchmarks. A
/// vectored page read counts once on Linux; on Windows every page is a call.
pub fn remote_reads() -> u64 {
    REMOTE_READS.get()
}

fn count_read() {
    REMOTE_READS.set(REMOTE_READS.get() + 1);
}

// Every remote access funnels through the three functions below, so the
// read counter, the test double and frame coherence each live in one place.

/// One exact read of the attached process.
fn read_remote(address: u64, buf: &mut [u8]) -> SysResult {
    count_read();
    #[cfg(any(test, feature = "testing"))]
    if let Some(result) = crate::testing::read(address, buf) {
        return result;
    }
    os::read_remote(address, buf)
}

/// Reads whole pages in one call; returns how many leading pages arrived.
///
/// # Safety
/// Every pointer in `bufs` must be valid for [`PAGE`](crate::frame::PAGE)
/// bytes of writes and the buffers must not overlap.
pub(crate) unsafe fn read_pages(addrs: &[u64], bufs: &[*mut u8]) -> usize {
    if addrs.is_empty() || bufs.is_empty() {
        return 0;
    }
    #[cfg(any(test, feature = "testing"))]
    // SAFETY: the caller upholds the same contract.
    if let Some(filled) = unsafe { crate::testing::read_pages(addrs, bufs) } {
        count_read();
        return filled;
    }
    // SAFETY: the caller upholds the same contract.
    unsafe { os::read_pages(addrs, bufs) }
}

/// Writes `data` at `address` and drops every open frame's pages, both
/// before and after the write (also when it fails part-way), so no frame on
/// any thread keeps a page fetched while the write was in flight.
#[track_caller]
pub fn write_bytes(address: impl Address, data: &[u8]) -> SysResult {
    let owner = crate::attached::generation();
    address.validate_game()?;
    let address = address.u64_address();
    crate::frame::invalidate();
    let result = crate::attached::attached_process(|process| {
        // Use the same process reference after checking its generation.
        // Reacquiring a PID or handle here could redirect a write.
        if crate::attached::generation() != owner {
            return Err(sys_error::SysError::NotAttached);
        }
        #[cfg(any(test, feature = "testing"))]
        if let Some(result) = crate::testing::write(address, data) {
            return result;
        }
        os::write_remote(process, address, data)
    })
    .flatten();
    crate::frame::invalidate();
    result
}

/// Writes what a remote call reads, unless a call still runs that may read it.
#[track_caller]
pub fn write_args<T: NoUninit>(address: impl Address, args: &[T]) -> SysResult {
    ensure_no_late_call()?;
    write_bytes(address, bytemuck::cast_slice(args))
}

/// What the game's own code can do with a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Read and change it.
    Write,
    /// Run code that veyveytool writes there.
    Execute,
}

/// Whether the game has `access` to all of `len` bytes at `address`.
pub fn allows(address: impl Address, len: usize, access: Access) -> SysResult<bool> {
    address.validate_game()?;
    let address = address.u64_address();
    #[cfg(any(test, feature = "testing"))]
    if let Some(mapped) = crate::testing::mapped(address, len) {
        return Ok(mapped);
    }
    os::allows(address, len as u64, access)
}

static ASM32: AsmFolder = veyveytool_game_macros::asm_folder!("src/sys/resources/asm32", x86);
static ASM64: AsmFolder = veyveytool_game_macros::asm_folder!("src/sys/resources/asm64");

/// Most bytes of code a custom remote call may pass.
pub const CUSTOM_CODE_MAX: u64 = 0x4f0;

/// Bytes a remote call writes in front of its code slot (the running flag).
pub const REMOTE_CALL_FLAG: u64 = 1;

/// Bytes a remote call adds after its code (a completion tail in place of
/// the final `ret`). Linux/Proton only, but cave layouts reserve it always.
pub const REMOTE_CALL_TAIL: u64 = 13;

/// Bytes the remote-thread trampoline takes from its slot.
pub fn trampoline_len() -> u64 {
    [&ASM32, &ASM64]
        .map(|asm| asm.get_function("run_thread").bytes.len() as u64)
        .into_iter()
        .max()
        .unwrap_or(0)
}

/// Bytes the overlay loader stub takes from its slot.
pub fn overlay_loader_len() -> u64 {
    ASM64.get_function("load_library").bytes.len() as u64
}

/// Reads `buf.len()` bytes at `address`, from the open [`crate::frame`] when
/// there is one.
#[track_caller]
pub fn read_bytes(address: impl Address, buf: &mut [u8]) -> SysResult {
    let owner = crate::attached::generation();
    address.validate_game()?;
    let address = address.u64_address();
    if crate::frame::read_frame(address, buf).is_none() {
        read_remote(address, buf)?;
    }
    if crate::attached::generation() != owner {
        return Err(sys_error::SysError::NotAttached);
    }
    Ok(())
}

/// Reads a `T` at `address`. `AnyBitPattern` makes any bytes the game holds a
/// valid `T` (no `bool`, no enums), so the read is sound whatever it returns.
#[track_caller]
pub fn read<T: AnyBitPattern>(address: impl Address) -> SysResult<T> {
    let mut value = std::mem::MaybeUninit::<T>::uninit();
    // SAFETY: `write_bytes` initializes every byte in place, padding included
    // (moving a `zeroed` value here could lose the padding), so the slice is
    // valid; after the read any bit pattern is a valid `T`.
    unsafe {
        value.as_mut_ptr().write_bytes(0, 1);
        let bytes = std::slice::from_raw_parts_mut(value.as_mut_ptr().cast(), size_of::<T>());
        read_bytes(address, bytes)?;
        Ok(value.assume_init())
    }
}

/// Writes `value` at `address`. `NoUninit` means every byte is defined.
#[track_caller]
pub fn write<T: NoUninit>(address: impl Address, value: T) -> SysResult {
    write_bytes(address, bytemuck::bytes_of(&value))
}

#[track_caller]
pub fn read_pointer(pointer: impl Address) -> SysResult<Pointer> {
    let address = if is_32() {
        read::<u32>(pointer).map(|addr| addr as u64)
    } else {
        read::<u64>(pointer)
    }?;

    Ok(Pointer::new(address, pointer.game()))
}

#[track_caller]
pub fn write_address(location: impl Address, address: impl Address) -> SysResult {
    if is_32() {
        write::<u32>(location, address.u64_address() as u32)
    } else {
        write::<u64>(location, address.u64_address())
    }
}

#[track_caller]
pub fn is_bit_set(pointer: impl Address, mask: u8) -> SysResult<bool> {
    read::<u8>(pointer).map(|byte| byte & mask != 0)
}

#[track_caller]
pub fn set_bit(pointer: impl Address, mask: u8, state: bool) -> SysResult {
    let current_byte = read::<u8>(pointer)?;

    let new_byte = match state {
        true => current_byte | mask,
        false => current_byte & !mask,
    };

    write::<u8>(pointer, new_byte)
}

#[track_caller]
pub fn install_hook(
    code: &[u8],
    code_location: impl Address,
    hook_location: impl Address,
    original_instruction_size: u64,
) -> SysResult {
    hook_location.validate_game()?;

    let hookbytes = get_hook_bytes(code_location, hook_location, original_instruction_size)?;
    write_changed(code_location, code)?;
    write_changed(hook_location, &hookbytes)
}

/// The game may be running a hook that is already there, so code that stays
/// the same isn't written again.
#[track_caller]
fn write_changed(location: impl Address, bytes: &[u8]) -> SysResult {
    let mut current = vec![0; bytes.len()];
    if read_bytes(location, &mut current).is_ok() && current == bytes {
        return Ok(());
    }
    write_bytes(location, bytes)
}

#[track_caller]
pub fn install_hook_and_patch_return_offset(
    mut fun: AsmFunction,
    code_location: impl Address,
    hook_location: impl Address,
    original_instruction_size: u64,
) -> SysResult {
    fun.patch_rel32(
        "return_offset",
        code_location.u64_address(),
        hook_location.add(original_instruction_size as i32),
        4,
    )?;

    install_hook(
        &fun.bytes,
        code_location,
        hook_location,
        original_instruction_size,
    )
}

pub struct PointerChain<A: Address> {
    pub start: A,
    pub offsets: &'static [i32],
}

impl<A: Address> PointerChain<A> {
    #[track_caller]
    pub fn follow_pointers(&self) -> SysResult<Pointer> {
        let mut pointer = read_pointer(self.start)?;
        let Some((last, rest)) = self.offsets.split_last() else {
            return Ok(pointer);
        };
        for offset in rest {
            pointer = read_pointer(pointer + *offset)?;
        }
        Ok(pointer + *last)
    }

    /// Whether every object on the way is there. An error says neither.
    #[track_caller]
    pub fn is_complete(&self) -> SysResult<bool> {
        let mut pointer = read_pointer(self.start)?;
        for offset in self.offsets.split_last().map_or(&[][..], |(_, rest)| rest) {
            if pointer.is_null() {
                return Ok(false);
            }
            pointer = read_pointer(pointer + *offset)?;
        }
        Ok(!pointer.is_null())
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        crate::{
            game_version::{EldenRingVersion, GameVersion},
            testing::FakeGame,
        },
    };

    #[test]
    fn pointer_chain_follows_offsets() {
        let mut game = FakeGame::new(GameVersion::EldenRing(EldenRingVersion::Version2_7_2));
        game.put(0x1000u64, 0x2000u64).put(0x2010u64, 0x3000u64);
        game.run(|| {
            let chain = PointerChain {
                start: 0x1000u64,
                offsets: &[0x10, 0x20],
            };
            assert_eq!(chain.follow_pointers().unwrap().address, 0x3020);
        });
    }

    #[test]
    fn a_missing_object_is_not_an_unreadable_one() {
        let game = |object: u64| {
            let mut game = FakeGame::new(GameVersion::EldenRing(EldenRingVersion::Version2_7_2));
            game.put(0x1000u64, 0x2000u64).put(0x2010u64, object);
            game
        };
        let chain = PointerChain {
            start: 0x1000u64,
            offsets: &[0x10, 0x20, 0x30],
        };
        let complete = || chain.is_complete();
        // What the last one points at may still be missing.
        let mut there = game(0x3000);
        there.put(0x3020u64, 0x4000u64);
        assert!(there.run(complete).0.unwrap());
        assert!(!game(0).run(complete).0.unwrap());
        assert!(game(0x9000).run(complete).0.is_err());
    }

    /// 32-bit games store 4-byte pointers.
    #[test]
    fn pointer_chain_reads_32_bit_pointers() {
        use crate::game_version::DarkSouls2Version;
        let mut game = FakeGame::new(GameVersion::DarkSouls2(DarkSouls2Version::Vanilla1_0_12));
        game.put(0x1000u64, 0x2000u32)
            .put(0x1004u64, 0xdead_beefu32)
            .put(0x2008u64, 0x3000u32);
        game.run(|| {
            assert!(crate::attached::is_32());
            let chain = PointerChain {
                start: 0x1000u64,
                offsets: &[0x8, 0x0],
            };
            assert_eq!(chain.follow_pointers().unwrap().address, 0x3000);
        });
    }

    #[test]
    fn empty_chain_is_the_start_pointer() {
        let mut game = FakeGame::new(GameVersion::EldenRing(EldenRingVersion::Version2_7_2));
        game.put(0x1000u64, 0x2000u64);
        game.run(|| {
            let chain = PointerChain {
                start: 0x1000u64,
                offsets: &[],
            };
            assert_eq!(chain.follow_pointers().unwrap().address, 0x2000);
        });
    }

    #[test]
    fn reattaching_during_address_resolution_cancels_the_write() {
        #[derive(Clone, Copy)]
        struct Reattaching;
        impl Address for Reattaching {
            fn game(&self) -> Option<crate::game_version::Game> {
                None
            }
            fn u64_address(&self) -> u64 {
                crate::testing::reattach();
                0x1000
            }
        }
        let mut game = FakeGame::new(GameVersion::EldenRing(EldenRingVersion::Version2_7_2));
        game.put(0x1000, 7u32);
        game.run(|| {
            assert!(matches!(
                write(Reattaching, 42u32),
                Err(sys_error::SysError::NotAttached)
            ));
            assert_eq!(read::<u32>(0x1000u64).unwrap(), 7);
        });
    }

    #[test]
    fn a_struct_with_padding_can_be_read() {
        #[derive(Clone, Copy)]
        #[repr(C)]
        struct Padded {
            small: u8,
            large: u32,
        }
        // SAFETY: zero and any other bytes are values of both fields.
        unsafe impl bytemuck::Zeroable for Padded {}
        // SAFETY: as above.
        unsafe impl AnyBitPattern for Padded {}
        let mut game = FakeGame::new(GameVersion::EldenRing(EldenRingVersion::Version2_7_2));
        game.put(0x1000u64, 7u64 << 32 | 3);
        game.run(|| {
            let read = read::<Padded>(0x1000u64).unwrap();
            assert_eq!((read.small, read.large), (3, 7));
        });
    }

    #[test]
    fn reads_need_an_attached_game() {
        assert!(read::<u32>(0x1000u64).is_err());
    }
}
