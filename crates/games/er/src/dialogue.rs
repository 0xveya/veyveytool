//! Skipping lines of dialogue without the wait in between.
//!
//! Whoever talks moves on as soon as the action button for it, row 6001 of
//! `ActionButtonParam`, was pressed. Each of these buttons has a time for which it
//! can't be pressed again, and for this one that's half a second, so hammering it
//! gets through two lines a second at most.

use {
    crate::scanned,
    veyveytool_memory::{
        attached::PerAttachment,
        sys::{
            read, read_bytes,
            sys_error::{SysError, SysResult},
            write,
        },
    },
};

const TABLE: u64 = 36;
const TABLE_NAME: &[u8] = b"ACTIONBUTTON_PARAM_ST\0";
const SKIP_LINE: u32 = 6001;
/// Seconds until the button can be pressed again.
const WAIT: u64 = 0x44;
const USUAL_WAIT: f32 = 0.51;

fn follow(at: u64) -> SysResult<u64> {
    match read::<u64>(at)? {
        0 => Err(SysError::UnsupportedFeature {
            feature: "Fast Dialogue",
        }),
        to => Ok(to),
    }
}

/// Where the wait is, once the game has loaded its tables.
fn wait() -> SysResult<u64> {
    let unsupported = SysError::UnsupportedFeature {
        feature: "Fast Dialogue",
    };
    let tables = follow(scanned::site(&scanned::SOLO_PARAM_REPOSITORY)?)?;
    let file = follow(tables + TABLE * 0x48 + 0x88)?;
    let table = follow(follow(file + 0x80)? + 0x80)?;
    let mut name = [0; TABLE_NAME.len()];
    read_bytes(table + read::<u64>(table + 0x10)?, &mut name)?;
    if name != TABLE_NAME {
        return Err(unsupported);
    }
    // The rows are in order: their number, and where they are in the table.
    let (mut low, mut high) = (0, u64::from(read::<u16>(table + 0xa)?));
    while low < high {
        let middle = low.midpoint(high);
        let [id, _, at, _, ..] = read::<[u32; 6]>(table + 0x40 + middle * 0x18)?;
        match id.cmp(&SKIP_LINE) {
            std::cmp::Ordering::Equal => return Ok(table + u64::from(at) + WAIT),
            std::cmp::Ordering::Less => low = middle + 1,
            std::cmp::Ordering::Greater => high = middle,
        }
    }
    Err(unsupported)
}

pub(crate) fn set_fast(on: bool) -> SysResult {
    /// What the game, or a mod of it, has there.
    static USUAL: PerAttachment<f32> = PerAttachment::new();
    let wait = wait()?;
    let usual = USUAL.get_or_try_init(|| {
        let now = read::<f32>(wait)?;
        SysResult::Ok(if now > 0. { now } else { USUAL_WAIT })
    })?;
    write(wait, if on { 0. } else { usual })
}

#[cfg(test)]
mod tests {
    use super::*;
    use veyveytool_memory::{
        game_version::{EldenRingVersion, GameVersion},
        testing::FakeGame,
    };

    const BASE: u64 = 0x1_4000_0000;
    const TABLES: u64 = 0x5000_0000;
    const FILE: u64 = 0x5100_0000;
    const DATA: u64 = 0x5200_0000;
    const TABLE_AT: u64 = 0x5300_0000;

    /// A game whose table has these rows, each with a wait of its number in seconds.
    fn game(rows: &[u32], name: &[u8]) -> FakeGame {
        let mut game = FakeGame::new(GameVersion::EldenRing(EldenRingVersion::Version2_7_2));
        // mov rcx, [rip + 0x1000], and nine bytes later the signature
        let mut code = [0; 0x100];
        code[..7].copy_from_slice(&[0x48, 0x8b, 0x0d, 0, 0x10, 0, 0]);
        code[0x10..0x15].copy_from_slice(&[0x45, 0x33, 0xc0, 0xba, 0x8f]);
        game.write(BASE, &[0; 0x1_0000])
            .write(BASE + 0x1000, &code)
            .put(BASE + 0x2007, TABLES)
            .put(TABLES + TABLE * 0x48 + 0x88, FILE)
            .put(FILE + 0x80, DATA)
            .put(DATA + 0x80, TABLE_AT)
            .write(TABLE_AT, &[0; 0x1000])
            .put(TABLE_AT + 0xa, rows.len() as u16)
            .put(TABLE_AT + 0x10, 0xf00_u64)
            .write(TABLE_AT + 0xf00, name);
        for (i, &id) in rows.iter().enumerate() {
            let at = 0x400 + i as u32 * 0x60;
            game.put(TABLE_AT + 0x40 + i as u64 * 0x18, [id, 0, at, 0, 0, 0])
                .put(TABLE_AT + u64::from(at) + WAIT, id as f32);
        }
        game
    }

    fn waits(rows: u64) -> Vec<f32> {
        let at = |i| TABLE_AT + 0x400 + i * 0x60 + WAIT;
        (0..rows).map(|i| read(at(i)).unwrap()).collect()
    }

    #[test]
    fn only_the_button_that_skips_a_line_loses_its_wait() {
        for rows in [&[6001][..], &[6000, 6001], &[1, 6000, 6001, 6100, 7000]] {
            let all: Vec<f32> = rows.iter().map(|&id| id as f32).collect();
            let without = all
                .iter()
                .map(|&wait| if wait == 6001. { 0. } else { wait });
            game(rows, TABLE_NAME).run(|| {
                set_fast(true).unwrap();
                assert_eq!(waits(rows.len() as u64), without.collect::<Vec<_>>());
                set_fast(true).unwrap();
                set_fast(false).unwrap();
                assert_eq!(waits(rows.len() as u64), all);
            });
        }
    }

    #[test]
    fn another_table_is_left_alone() {
        for (rows, name) in [
            (&[6000, 6100][..], TABLE_NAME),
            (&[6001], b"SOMETHING_ELSE_PARAM_S"),
        ] {
            game(rows, name).run(|| {
                let before = waits(rows.len() as u64);
                assert!(set_fast(true).is_err());
                assert_eq!(waits(rows.len() as u64), before);
            });
        }
    }
}
