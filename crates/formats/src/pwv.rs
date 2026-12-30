//! Which bodies of a character's ragdoll touch others (`.hkxpwv` of Elden Ring).
use crate::reader::Reader;
use anyhow::{Result, ensure};

/// How a body begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Body {
    /// The events of animations change all bodies of a group.
    pub group: u8,
    pub state: State,
    /// It only exists while the character shows this part of the model.
    pub part: Option<u8>,
}

/// What a body does when something touches it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State(pub u8);

impl State {
    /// Whether it stops others. Of 0 to 3, the first two can be hit, and every second one
    /// lets others through.
    pub fn blocks(self) -> bool {
        matches!(self.0, 0 | 2)
    }
}

/// One for each bone of the ragdoll. Those with a body come first.
pub fn read(data: &[u8]) -> Result<Vec<Body>> {
    const VERSION: u32 = 2;
    const COUNT_AT: usize = 10;
    const ROW: usize = 16;
    /// The value of a body that doesn't depend on a part.
    const ALWAYS: u8 = 0xFF;
    let reader = Reader::new(data);
    let version = reader.u32_at(0)?;
    ensure!(version == VERSION, "unknown version {version}");
    let count = usize::from(reader.u16_at(COUNT_AT)?);
    // They are the last table of the file.
    let rows = data.len().checked_sub(count * ROW);
    let rows = reader.slice(rows.unwrap_or(data.len()), count * ROW)?;
    let bodies = rows.as_chunks::<ROW>().0.iter().map(|row| {
        let flags = u32::from_le_bytes([row[4], row[5], row[6], row[7]]);
        Body {
            group: row[4],
            state: State((flags >> 12) as u8),
            part: Some(row[8]).filter(|part| *part != ALWAYS),
        }
    });
    Ok(bodies.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bodies_are_the_last_table() {
        let mut data = vec![0; 40];
        data[0] = 2;
        data[10] = 2;
        // The state is made of the upper half of the second byte and the lower half of the
        // third one.
        data.extend([9, 9, 9, 9, 5, 0x1F, 0xF0, 9, 0xFF, 9, 9, 9, 9, 9, 9, 9]);
        data.extend([0, 0, 0, 0, 3, 0x20, 0, 0, 13, 0, 0, 0, 0, 0, 0, 0]);
        let bodies = read(&data).unwrap();
        let body = |group, state, part| Body {
            group,
            state: State(state),
            part,
        };
        assert_eq!(bodies, [body(5, 1, None), body(3, 2, Some(13))]);
        assert!(read(&data[..20]).is_err());
    }
}
