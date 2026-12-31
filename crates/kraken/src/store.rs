//! Packs without a packer: blocks can also hold their bytes as they are.
use crate::{BLOCK, Block, Result};

/// `data` in blocks that aren't packed, 2 bytes longer per [`BLOCK`].
pub fn store(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len().div_ceil(BLOCK) * 2);
    for block in data.chunks(BLOCK) {
        push(&mut out, block, true);
    }
    out
}

/// `after` with the blocks of `packed` that hold the same as in `before`. The
/// others aren't packed.
pub fn patch(packed: &[u8], before: &[u8], after: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(packed.len());
    let mut packed = packed;
    let mut unpacked = before.chunks(BLOCK);
    // Whether a block looks back at one that changed.
    let mut changed = false;
    for new in after.chunks(BLOCK) {
        let Some(old) = unpacked.next() else {
            push(&mut out, new, true);
            continue;
        };
        let (block, rest) = Block::split(packed, old.len())?;
        let same = &packed[..packed.len() - rest.len()];
        changed = old != new || (changed && !block.is_first);
        if changed {
            push(&mut out, new, block.is_first);
        } else {
            out.extend_from_slice(same);
        }
        packed = rest;
    }
    Ok(out)
}

fn push(out: &mut Vec<u8>, block: &[u8], is_first: bool) {
    out.extend([if is_first { 0xCC } else { 0x4C }, 6]);
    out.extend_from_slice(block);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kraken;

    fn unpack(packed: &[u8], size: usize) -> Vec<u8> {
        let mut out = vec![0; size];
        Kraken::default().unpack(packed, &mut out).unwrap();
        out
    }

    #[test]
    fn stored_data_unpacks_to_itself() {
        for size in [0, 1, BLOCK, BLOCK * 2 + 5] {
            let data: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
            assert_eq!(unpack(&store(&data), size), data);
        }
    }

    #[test]
    fn only_changed_blocks_are_stored() {
        // Four blocks of one byte over and over, the last a short one.
        let size = BLOCK * 3 + 7;
        let packed = [0x8C, 6, 7, 0xFF, 0xFF, 9].repeat(4);
        let before = unpack(&packed, size);
        assert_eq!(patch(&packed, &before, &before).unwrap(), packed);
        let mut after = before.clone();
        after[BLOCK + 3] = 1;
        let patched = patch(&packed, &before, &after).unwrap();
        assert_eq!(patched.len(), 3 * 6 + 2 + BLOCK);
        assert_eq!(unpack(&patched, size), after);
        // Longer and shorter data work as well.
        for size in [BLOCK, BLOCK + 9, BLOCK * 5] {
            after.resize(size, 3);
            let patched = patch(&packed, &before, &after).unwrap();
            assert_eq!(unpack(&patched, size), after);
        }
    }

    #[test]
    fn blocks_that_look_back_at_a_change_are_stored() {
        let mut packed = [0x8C, 6, 7, 0xFF, 0xFF, 9].repeat(3);
        packed[6] = 0x0C;
        let before = vec![9; BLOCK * 3];
        let mut after = before.clone();
        after[0] = 1;
        let patched = patch(&packed, &before, &after).unwrap();
        assert_eq!(patched.len(), 2 * (2 + BLOCK) + 6);
        assert_eq!(unpack(&patched, after.len()), after);
    }
}
