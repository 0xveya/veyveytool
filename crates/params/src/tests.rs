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
