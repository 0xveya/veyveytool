//! Event flags as Dark Souls Remastered and III keep them: a group of 10,000
//! for each map, and one for what belongs to no map.
//!
//! In `13010800` the first digit is the kind, `30` the area, `1` the block,
//! `0` the thousand and `800` the flag.
use veyveytool_memory::sys::{read, sys_error::SysResult};

/// Whether the flag `id` of the manager at `manager` is on. `group` numbers a
/// map by its area and block; flags of a map without one are off.
pub fn is_on(
    manager: u64,
    id: u32,
    group: impl FnOnce(u32, u32) -> SysResult<Option<u32>>,
) -> SysResult<bool> {
    let digit = |unit: u32| u64::from(id / unit % 10);
    let (area, block) = (id / 100_000 % 100, id / 10_000 % 10);
    let group = if area >= 90 || area + block == 0 {
        0
    } else {
        match group(area, block)? {
            Some(group) => u64::from(group) + 1,
            None => return Ok(false),
        }
    };
    // Wraps like the game's pointers, so garbage fails to be read.
    let follow = |at: u64, offset: u64| read::<u64>(at.wrapping_add(offset));
    let kinds = follow(manager, 0x218)?;
    let groups = follow(kinds, digit(10_000_000) * 0x18)?;
    let words = follow(groups, group * 0xa8 + digit(1000) * 0x10)?;
    let flag = id % 1000;
    let word = read::<u32>(words.wrapping_add(u64::from(flag / 32) * 4))?;
    Ok(word >> (31 - flag % 32) & 1 == 1)
}
