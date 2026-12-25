//! The special effects a character has, as the games chain them.
use {
    anyhow::ensure,
    veyveytool_memory::{address::Pointer, slice_ops::read_from_slice, sys::read},
};

/// One active effect and its remaining time.
#[derive(Clone, Copy, Debug)]
pub struct ActiveEffect {
    pub id: u32,
    pub time_left: f32,
    pub duration: f32,
}

/// Where the fields of an effect are.
pub struct Layout {
    pub id: u64,
    pub next: u64,
    pub time_left: u64,
    pub duration: u64,
}

/// Whether one of the chain that starts with `node` matches. It takes one read
/// of `SIZE` bytes per effect. A chain that loops back on itself (an effect
/// freed mid-walk) is an error, not a hang.
pub fn any<const SIZE: usize>(
    mut node: Pointer,
    layout: &Layout,
    mut matches: impl FnMut(ActiveEffect) -> bool,
) -> anyhow::Result<bool> {
    // A node to come back to in a loop, replaced after 1, 2, 4, … steps.
    let mut mark = 0;
    for step in 1u32.. {
        if node.is_null() {
            break;
        }
        ensure!(
            step <= 1024 && node.address != mark,
            "Invalid special effect chain"
        );
        if step.is_power_of_two() {
            mark = node.address;
        }
        let data = read::<[u8; SIZE]>(node)?;
        if matches(ActiveEffect {
            id: read_from_slice(&data, layout.id)?,
            time_left: read_from_slice(&data, layout.time_left)?,
            duration: read_from_slice(&data, layout.duration)?,
        }) {
            return Ok(true);
        }
        node = Pointer::new(read_from_slice(&data, layout.next)?, node.game);
    }
    Ok(false)
}
