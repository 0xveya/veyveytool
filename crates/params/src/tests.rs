use super::*;

/// A short-format PARAM with `rows` (id, offset) and `len` total bytes.
fn param(rows: &[(i32, u32)], len: usize) -> Vec<u8> {
    let mut data = vec![0u8; len.max(0x30 + rows.len() * 12 + 1)];
    data[0x0A..0x0C].copy_from_slice(&(rows.len() as u16).to_le_bytes());
    for (i, (id, offset)) in rows.iter().enumerate() {
        let at = 0x30 + i * 12;
        data[at..at + 4].copy_from_slice(&id.to_le_bytes());
        data[at + 4..at + 8].copy_from_slice(&offset.to_le_bytes());
    }
    data
}

#[test]
fn rows_are_read() {
    let data = param(&[(10, 0x60), (20, 0x70)], 0x80);
    let p = Param::parse(data).unwrap();
    assert_eq!(p.ids(), &[10, 20]);
    assert_eq!(p.row(20).unwrap().len(), 0x10);
}

#[test]
fn rows_past_the_end_are_rejected() {
    assert!(Param::parse(param(&[(1, 0x60), (2, 0x7FFF_FFF0)], 0x80)).is_err());
    assert!(Param::parse(param(&[(1, 0x60), (2, 0x60)], 0x80)).is_err());
    // A row offset pointing into the header/row table.
    assert!(Param::parse(param(&[(1, 0x10), (2, 0x60)], 0x80)).is_err());
}

#[test]
fn truncated_row_table_is_rejected() {
    let mut data = param(&[(1, 0x60)], 0x41);
    data[0x0A..0x0C].copy_from_slice(&500u16.to_le_bytes());
    assert!(Param::parse(data).is_err());
}

#[test]
fn rows_with_the_same_name_do_not_multiply_it() {
    let named = |rows: usize, length: usize| {
        let end = 0x30 + rows * 12;
        let mut data = param(&vec![(0, 0); rows], end + length + 1 + rows);
        for row in 0..rows {
            let at = 0x30 + row * 12;
            let fields = [row, end + length + 1 + row, end];
            for (i, field) in fields.iter().enumerate() {
                data[at + i * 4..at + i * 4 + 4].copy_from_slice(&(*field as u32).to_le_bytes());
            }
        }
        data[end..end + length].fill(b'a');
        data
    };
    let few = Param::parse(named(20, 1000)).unwrap();
    assert_eq!(few.names[&19].len(), 1000);
    assert!(Param::parse(named(20_000, 100_000)).is_err());
}

#[test]
fn a_projectile_is_followed_to_its_last_stage() {
    const ROW: usize = 0x110;
    const HIT_BULLET: usize = 0x68;
    // Morgott's geysers: 2130060 to 2130065, of which only the last one stays.
    let ids = 60..=65;
    let first = 0x30 + 6 * 12;
    let rows: Vec<(i32, u32)> = ids.clone().zip((first..).step_by(ROW)).collect();
    let mut data = param(&rows, first as usize + 6 * ROW);
    for (id, at) in &rows {
        // The last one leads back to the first.
        let next: i32 = if *id == 65 { 60 } else { id + 1 };
        data[*at as usize + HIT_BULLET..][..4].copy_from_slice(&next.to_le_bytes());
    }
    let empty = || Param::parse(param(&[(1, 0x40)], 0x80)).unwrap();
    let params = GameParams {
        layout: Layout::Er,
        atk: empty(),
        own_atk: None,
        behavior: empty(),
        knockback: None,
        npc: None,
        bullet: Some(Param::parse(data).unwrap()),
        think: None,
    };
    let tree = params.bullet_tree(60);
    let found: Vec<i32> = tree.iter().map(|node| node.bullet).collect();
    assert_eq!(found, ids.collect::<Vec<_>>());
}

#[test]
fn a_hit_throws_as_long_as_its_level_says() {
    const ROW: usize = 456;
    const FIRST: usize = 0x50;
    let with = |id, floats: &[(usize, f32)], level| {
        let mut data = param(&[(id, FIRST as u32)], FIRST + ROW);
        data[FIRST + 0x72] = level;
        for (at, value) in floats {
            data[FIRST + at..][..4].copy_from_slice(&value.to_le_bytes());
        }
        Param::parse(data).unwrap()
    };
    // The game keeps the times of level 4 in the sixth column: 0.5 s, and 0.7 s slower.
    let times = [
        (5 * 4, 0.5),
        (0x3C + 5 * 4, 0.7),
        (4 * 4, 9.),
        (0x3C + 4 * 4, 9.),
    ];
    let params = |distance, level| GameParams {
        layout: Layout::Er,
        atk: with(10, &[(0x10, distance)], level),
        own_atk: None,
        behavior: with(1, &[], 0),
        knockback: Some(with(1, &times, 0)),
        npc: None,
        bullet: None,
        think: None,
    };
    let throw = Knockback {
        distance: 3.,
        holds: 0.5,
        slows: 0.7,
    };
    assert_eq!(params(3., 4).knockback(10), Some(throw));
    // One without a distance or a level throws nobody.
    assert_eq!(params(0., 4).knockback(10), None);
    assert_eq!(params(3., 0).knockback(10), None);
}
