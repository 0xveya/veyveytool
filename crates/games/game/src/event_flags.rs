//! Event flags as Bloodborne and Elden Ring keep them: blocks of bits, found
//! through a search tree of block numbers.
use veyveytool_memory::{
    slice_ops::read_from_slice,
    sys::{
        is_bit_set, read,
        sys_error::{AccessType, SysError, SysResult},
    },
};

/// More steps than a balanced tree of every block there could be is deep. A
/// tree the game is just changing can lead around in circles.
const MAX_DEPTH: usize = 64;

struct Manager {
    /// Flags in a block.
    block_flags: u32,
    /// Bytes in a block.
    block_bytes: u32,
    blocks: u64,
    tree: u64,
}

impl Manager {
    fn read(at: u64) -> SysResult<Self> {
        let bytes = read::<[u8; 0x40]>(at)?;
        Ok(Self {
            block_flags: read_from_slice(&bytes, 0x1c)?,
            block_bytes: read_from_slice(&bytes, 0x20)?,
            blocks: read_from_slice(&bytes, 0x28)?,
            tree: read_from_slice(&bytes, 0x38)?,
        })
    }
}

#[derive(Clone, Copy)]
enum Storage {
    /// The number of a block among the manager's.
    Shared(u32),
    /// A block of its own.
    Own(u64),
    None,
}

struct Node {
    left: u64,
    right: u64,
    is_end: bool,
    block: u32,
    storage: Storage,
}

impl Node {
    fn read(at: u64) -> SysResult<Self> {
        let bytes = read::<[u8; 0x38]>(at)?;
        Ok(Self {
            left: read_from_slice(&bytes, 0x0)?,
            right: read_from_slice(&bytes, 0x10)?,
            is_end: read_from_slice::<u8>(&bytes, 0x19)? != 0,
            block: read_from_slice(&bytes, 0x20)?,
            storage: match read_from_slice::<u32>(&bytes, 0x28)? {
                1 => Storage::Shared(read_from_slice(&bytes, 0x30)?),
                2 => Storage::Own(read_from_slice(&bytes, 0x30)?),
                _ => Storage::None,
            },
        })
    }
}

/// Where the storage of `block` is, if the tree knows it.
fn find(tree: u64, block: u32) -> SysResult<Option<Storage>> {
    let mut at = read::<u64>(tree.wrapping_add(0x8))?;
    let mut candidate = None;
    for _ in 0..MAX_DEPTH {
        let node = Node::read(at)?;
        if node.is_end {
            return Ok(candidate
                .filter(|&(found, _)| found == block)
                .map(|(_, storage)| storage));
        }
        at = if node.block < block {
            node.right
        } else {
            candidate = Some((node.block, node.storage));
            node.left
        };
    }
    Err(SysError::Io {
        access_type: AccessType::Read("event flag tree"),
        address: tree,
        error_kind: std::io::ErrorKind::InvalidData,
        os_error: None,
        location: std::panic::Location::caller(),
    })
}

/// Whether the flag `id` of the manager at `manager` is on. Flags without
/// storage are off.
pub fn is_on(manager: u64, id: u32) -> SysResult<bool> {
    let manager = Manager::read(manager)?;
    let Some(block) = id.checked_div(manager.block_flags) else {
        return Ok(false);
    };
    let storage = match find(manager.tree, block)? {
        // Wraps like the game's pointers, so garbage fails to be read.
        Some(Storage::Shared(index)) => manager
            .blocks
            .wrapping_add(u64::from(manager.block_bytes) * u64::from(index)),
        Some(Storage::Own(at)) => at,
        Some(Storage::None) | None => 0,
    };
    if storage == 0 {
        return Ok(false);
    }
    let bit = id % manager.block_flags;
    let byte = storage.wrapping_add(u64::from(bit >> 3));
    is_bit_set(byte, 1 << (7 - (bit & 7)))
}
