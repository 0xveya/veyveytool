use {
    anyhow::{Context, bail, ensure},
    pelite::pe64::{Pe, PeFile, imports::Import},
    std::sync::Mutex,
    veyveytool_memory::{
        address::Pointer,
        attached,
        game_version::Game,
        slice_ops::read_from_slice,
        sys::{
            self,
            call::{self, Arg},
            sys_error::{SysError, SysResult},
        },
    },
};

pub(crate) fn ensure_game() -> SysResult {
    if attached::game()? != Game::DarkSouls1 {
        return Err(SysError::InvalidGame {
            expected: Game::DarkSouls1,
        });
    }
    Ok(())
}

pub(crate) fn ptr(address: u64) -> Pointer {
    Pointer::new(address, Some(Game::DarkSouls1))
}

/// A character pointer must be checked before adding field offsets.
pub(crate) fn non_null(pointer: SysResult<Pointer>) -> SysResult<Pointer> {
    let pointer = pointer?;
    if pointer.is_null() {
        return Err(SysError::NullPointer { pointer_type: None });
    }
    Ok(pointer)
}

// Serializes the shared code and argument buffers across frontend calls.
static RUNTIME: Mutex<()> = Mutex::new(());
const MAGIC: u64 = u64::from_le_bytes(*b"GUBDSR01");
const SIZE: u32 = 0x8000;
/// Where the bootstrap's code starts in the gap. The byte in front of it is
/// the call's running flag, which must not be the game's.
const CODE: usize = 0x10;

fn bootstrap_code(hint: u64, virtual_alloc: u64, result: u64) -> Vec<u8> {
    // Win64 ABI: shadow space and stack alignment; store the full 64-bit result.
    let mut code = vec![0x48, 0x83, 0xec, 0x28, 0x48, 0xb9];
    code.extend_from_slice(&hint.to_le_bytes());
    code.push(0xba);
    code.extend_from_slice(&SIZE.to_le_bytes());
    code.extend_from_slice(&[
        0x41, 0xb8, 0x00, 0x30, 0x00, 0x00, 0x41, 0xb9, 0x40, 0x00, 0x00, 0x00, 0x48, 0xb8,
    ]);
    code.extend_from_slice(&virtual_alloc.to_le_bytes());
    code.extend_from_slice(&[0xff, 0xd0, 0x48, 0xa3]);
    code.extend_from_slice(&result.to_le_bytes());
    code.extend_from_slice(&[0x48, 0x83, 0xc4, 0x28, 0xc3]);
    code
}

fn bootstrap_hint(gap: &[u8; 0x300], base: u64, virtual_alloc: u64, result: u64) -> Option<u64> {
    let gap = &gap[CODE..];
    let hint = u64::from_le_bytes(gap[6..14].try_into().unwrap());
    let distance = base.checked_sub(hint)?;
    if !(0x30000..0x40000000).contains(&distance) || distance % 0x10000 != 0 {
        return None;
    }
    let code = bootstrap_code(hint, virtual_alloc, result);
    // Unix replaces the final ret with a completion flag setter.
    gap.starts_with(&code[..code.len() - 1]).then_some(hint)
}

#[derive(Debug, PartialEq)]
enum BootstrapState {
    Available,
    Allocated(u64),
    Occupied,
}

fn bootstrap_state(
    gap: &[u8; 0x300],
    base: u64,
    virtual_alloc: u64,
    result: u64,
) -> BootstrapState {
    let magic = u64::from_le_bytes(gap[0x100..0x108].try_into().unwrap());
    if *gap == [0; 0x300] {
        return BootstrapState::Available;
    }
    if magic != MAGIC && (magic != 0 || bootstrap_hint(gap, base, virtual_alloc, result).is_none())
    {
        return BootstrapState::Occupied;
    }
    match u64::from_le_bytes(gap[0x108..0x110].try_into().unwrap()) {
        0 => BootstrapState::Available,
        allocation => BootstrapState::Allocated(allocation),
    }
}

fn import(pe: PeFile<'_>, name: &[u8]) -> anyhow::Result<Pointer> {
    for descriptor in pe.imports()? {
        if !descriptor
            .dll_name()?
            .as_ref()
            .eq_ignore_ascii_case(b"kernel32.dll")
        {
            continue;
        }
        for (index, entry) in descriptor.int()?.enumerate() {
            if let Import::ByName { name: imported, .. } = entry?
                && imported.as_ref() == name
            {
                return Ok(ptr(attached::module_base()
                    + descriptor.image().FirstThunk as u64
                    + index as u64 * 8));
            }
        }
    }
    bail!("missing kernel32 import {}", String::from_utf8_lossy(name))
}

fn spawn(start: Pointer, code: Vec<u8>, scratch: Pointer, pe: PeFile<'_>) -> anyhow::Result<()> {
    #[cfg(unix)]
    sys::spawn_thread_join(
        scratch,
        start,
        code,
        import(pe, b"CreateThread")?,
        import(pe, b"CloseHandle")?,
    )?;
    #[cfg(windows)]
    {
        let _ = (scratch, pe);
        sys::spawn_thread_join(start, code)?;
    }
    Ok(())
}

/// Allocates a persistent cave near the module. A small PE alignment gap bootstraps VirtualAlloc.
fn cave() -> anyhow::Result<Pointer> {
    ensure_game()?;
    let file = pelite::FileMap::open(&attached::path()?)?;
    let pe = PeFile::from_bytes(&file)?;
    let section = pe
        .section_headers()
        .iter()
        .find(|section| {
            section.Characteristics & 0x2000_0000 != 0
                && (0x1000 - (section.VirtualAddress + section.VirtualSize) % 0x1000) % 0x1000
                    >= 0x300
        })
        .context("no executable alignment gap for the DSR bootstrap")?;
    let bootstrap =
        ptr(attached::module_base() + (section.VirtualAddress + section.VirtualSize) as u64);
    let marker = bootstrap + 0x100u64;
    let result = bootstrap + 0x108u64;
    let magic = sys::read::<u64>(marker)?;
    let allocation = sys::read::<u64>(result)?;
    if magic == MAGIC && allocation != 0 {
        return Ok(ptr(allocation));
    }
    let virtual_alloc = sys::read::<u64>(import(pe, b"VirtualAlloc")?)?;
    let gap = sys::read::<[u8; 0x300]>(bootstrap)?;
    match bootstrap_state(&gap, attached::module_base(), virtual_alloc, result.address) {
        BootstrapState::Occupied => bail!("DSR bootstrap gap is occupied"),
        BootstrapState::Allocated(allocation) => {
            sys::write(marker, MAGIC)?;
            return Ok(ptr(allocation));
        }
        BootstrapState::Available => {}
    }
    // Claim the gap before spawning, including when creation or joining later times out.
    sys::write(marker, MAGIC)?;
    let distance = bootstrap_hint(&gap, attached::module_base(), virtual_alloc, result.address)
        .map_or(0x30000, |hint| attached::module_base() - hint);
    for distance in (distance..0x40000000u64).step_by(0x10000) {
        let code = bootstrap_code(
            attached::module_base() - distance,
            virtual_alloc,
            result.address,
        );
        spawn(bootstrap + CODE as u64, code, bootstrap + 0x180u64, pe)?;
        let allocation = sys::read::<u64>(result)?;
        if allocation != 0 {
            sys::write(marker, MAGIC)?;
            return Ok(ptr(allocation));
        }
    }
    bail!("could not allocate a DSR code cave near the module")
}

pub(crate) fn with_cave<T>(f: impl FnOnce(Pointer) -> anyhow::Result<T>) -> anyhow::Result<T> {
    let _guard = RUNTIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    sys::ensure_no_late_call()?;
    f(cave()?)
}

pub(crate) fn call(function: Pointer, args: &[Arg]) -> anyhow::Result<()> {
    with_cave(|cave| call_with(cave, function, args))
}

pub(crate) fn call_with(cave: Pointer, function: Pointer, args: &[Arg]) -> anyhow::Result<()> {
    let code = call::practice_call(function, args, call::Convention::Cdecl)?;
    run_code(cave, &code)
}

pub fn load_overlay(bytes: &[u8]) -> anyhow::Result<()> {
    with_cave(|cave| {
        let file = pelite::FileMap::open(&attached::path()?)?;
        let pe = PeFile::from_bytes(&file)?;
        let code = call::overlay_loader(import(pe, b"LoadLibraryW")?, cave + 0x100u64, bytes)?;
        spawn(cave + 0x400u64, code, cave + 0x10u64, pe)
    })
}

pub(crate) fn run_code(cave: Pointer, code: &[u8]) -> anyhow::Result<()> {
    ensure!(
        code.last() == Some(&0xc3) && code.len() <= 0x4f0,
        "Invalid DSR practice template"
    );
    let file = pelite::FileMap::open(&attached::path()?)?;
    spawn(
        cave + 0x500u64,
        code.to_vec(),
        cave + 0x10u64,
        PeFile::from_bytes(&file)?,
    )
}

pub(crate) fn read_cave() -> anyhow::Result<Pointer> {
    with_cave(Ok)
}

pub(crate) fn relocate(
    bytes: &mut [u8],
    code: Pointer,
    patches: &[(usize, u64, Pointer)],
) -> anyhow::Result<()> {
    for &(displacement, next_instruction, destination) in patches {
        let relative =
            i32::try_from(destination.address as i64 - (code.address + next_instruction) as i64)?;
        bytes[displacement..displacement + 4].copy_from_slice(&relative.to_le_bytes());
    }
    Ok(())
}

pub(crate) fn set_hook(
    code: Pointer,
    hook: Pointer,
    original: &[u8],
    bytes: &[u8],
    state: bool,
) -> anyhow::Result<()> {
    let current = read_bytes(hook, original.len())?;
    let active = current != original && current.first() == Some(&0xe9);
    if active {
        ensure!(
            sys::read::<i32>(hook + 1u64)? as i64 + hook.address as i64 + 5 == code.address as i64,
            "DSR hook belongs to another tool"
        );
    } else {
        for (index, expected) in original.iter().enumerate() {
            ensure!(
                sys::read::<u8>(hook + index as u64)? == *expected,
                "unexpected DSR hook instruction"
            );
        }
    }
    if active == state {
        return Ok(());
    }
    if state {
        sys::install_hook(bytes, code, hook, original.len() as u64)?;
    } else {
        sys::write_bytes(hook, original)?;
    }
    Ok(())
}

/// Takes out every hook it can, given as its code, its place and what was
/// there, and returns the first error.
pub(crate) fn remove_hooks<'a>(
    hooks: impl DoubleEndedIterator<Item = (Pointer, Pointer, &'a [u8])>,
) -> anyhow::Result<()> {
    let mut result = Ok(());
    for (code, hook, original) in hooks.rev() {
        result = result.and(set_hook(code, hook, original, &[], false));
    }
    result
}

pub(crate) fn characters() -> anyhow::Result<Vec<Pointer>> {
    let world = non_null(sys::read_pointer(
        crate::offsets::Offset::WorldChrMan.get()?,
    ))?;
    let count = sys::read::<u32>(world + 0x28u64)?;
    ensure!(count <= 1024, "invalid DSR character block count");
    let blocks = non_null(sys::read_pointer(world + 0x30u64))?;
    let mut characters = Vec::new();
    for index in 0..count {
        let block = blocks + index as u64 * 0xe8;
        let count = sys::read::<u32>(block + 0x48u64)?;
        ensure!(count <= 4096, "invalid DSR character count");
        if count == 0 {
            continue;
        }
        let entries = non_null(sys::read_pointer(block + 0x50u64))?;
        each_record(entries, count as usize, 0x38, |entry| {
            let pointer = ptr(read_from_slice(entry, 0)?);
            if !pointer.is_null() {
                characters.push(pointer);
            }
            Ok(())
        })?;
    }
    Ok(characters)
}

/// Go through records that lie next to each other, a page's worth at a time.
pub(crate) fn each_record(
    first: Pointer,
    count: usize,
    size: usize,
    mut visit: impl FnMut(&[u8]) -> SysResult,
) -> SysResult {
    let mut bytes = vec![0; size * count.min(0x10000 / size)];
    let mut done = 0;
    while done < count {
        let part = &mut bytes[..size * (count - done).min(0x10000 / size)];
        sys::read_bytes(first + (done * size) as u64, part)?;
        part.chunks_exact(size).try_for_each(&mut visit)?;
        done += part.len() / size;
    }
    Ok(())
}

pub(crate) fn read_bytes(address: Pointer, length: usize) -> SysResult<Vec<u8>> {
    let mut bytes = vec![0; length];
    sys::read_bytes(address, &mut bytes)?;
    Ok(bytes)
}

// The bootstrap and its completion tail end before the marker.
const _: () = assert!(CODE + 0x60 <= 0x100);

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 0x140000000;
    const VIRTUAL_ALLOC: u64 = 0x7fff12345678;
    const RESULT: u64 = BASE + 0x123108;

    fn stale_gap() -> [u8; 0x300] {
        let code = bootstrap_code(BASE - 0x50000, VIRTUAL_ALLOC, RESULT);
        let mut gap = [0; 0x300];
        gap[CODE..CODE + code.len()].copy_from_slice(&code);
        gap
    }

    fn state(gap: &[u8; 0x300]) -> BootstrapState {
        bootstrap_state(gap, BASE, VIRTUAL_ALLOC, RESULT)
    }

    #[test]
    fn recovers_unmarked_bootstrap_and_adopts_completed_allocation() {
        assert_eq!(state(&[0; 0x300]), BootstrapState::Available);
        let mut gap = stale_gap();
        assert_eq!(state(&gap), BootstrapState::Available);
        gap[0x108..0x110].copy_from_slice(&(BASE - 0x50000).to_le_bytes());
        assert_eq!(state(&gap), BootstrapState::Allocated(BASE - 0x50000));
    }

    #[test]
    fn recognizes_unix_bootstrap_with_completion_flag_setter() {
        let mut gap = stale_gap();
        let end = CODE + bootstrap_code(BASE - 0x50000, VIRTUAL_ALLOC, RESULT).len() - 1;
        let mut tail = vec![0x48, 0xb8];
        let flag = RESULT - 0x108 + CODE as u64 - 1;
        assert!(flag >= RESULT - 0x108, "the flag is in the gap");
        tail.extend_from_slice(&flag.to_le_bytes());
        tail.extend_from_slice(&[0xc6, 0x00, 0x00, 0xc3]);
        gap[end..end + tail.len()].copy_from_slice(&tail);
        gap[0x17f] = 1;
        assert_eq!(state(&gap), BootstrapState::Available);
    }

    #[test]
    fn rejects_foreign_code_addresses_and_markers() {
        let code_len = bootstrap_code(BASE - 0x50000, VIRTUAL_ALLOC, RESULT).len();
        for index in 0..code_len - 1 {
            if (6..14).contains(&index) {
                continue;
            }
            let mut gap = stale_gap();
            gap[CODE + index] ^= 1;
            assert_eq!(state(&gap), BootstrapState::Occupied, "byte {index}");
        }
        let mut gap = stale_gap();
        gap[CODE + 6..CODE + 14].copy_from_slice(&BASE.to_le_bytes());
        assert_eq!(state(&gap), BootstrapState::Occupied);
        gap = stale_gap();
        gap[0x100] = 1;
        assert_eq!(state(&gap), BootstrapState::Occupied);
        gap = [0; 0x300];
        gap[0x108..0x110].copy_from_slice(&BASE.to_le_bytes());
        assert_eq!(state(&gap), BootstrapState::Occupied);
    }

    #[test]
    fn owned_gap_survives_interrupted_code_write() {
        let mut gap = [0; 0x300];
        gap[0x100..0x108].copy_from_slice(&MAGIC.to_le_bytes());
        gap[CODE..CODE + 3].copy_from_slice(&[0x48, 0x83, 0xec]);
        assert_eq!(state(&gap), BootstrapState::Available);
        gap[0x108..0x110].copy_from_slice(&BASE.to_le_bytes());
        assert_eq!(state(&gap), BootstrapState::Allocated(BASE));
    }
}
