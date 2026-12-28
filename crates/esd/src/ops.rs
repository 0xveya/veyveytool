//! Expression bytecode as operations, to work values out instead of writing
//! them as text.

/// One operation of the stack machine an expression is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Number(f64),
    /// Calls the function whose id lies below this many arguments.
    Call(u8),
    Binary(Binary),
    Negate,
    Not,
    /// Copies the top of the stack to a register and leaves it there.
    Store(u8),
    Load(u8),
    /// The state group's argument with the number on top of the stack.
    Argument,
    /// What the state group called last returned.
    CallResult,
    /// What [`Op::CallResult`] is while the called group still runs.
    CallOngoing,
    /// Text and anything unknown: a value nobody can work with.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binary {
    Add,
    Subtract,
    Multiply,
    Divide,
    AtMost,
    AtLeast,
    Less,
    Greater,
    Equal,
    NotEqual,
    And,
    Or,
}

/// The operations of `code`, up to its end marker.
pub fn operations(code: &[u8]) -> Vec<Op> {
    let mut out = Vec::with_capacity(code.len());
    let mut at = 0;
    while let Some(&byte) = code.get(at) {
        at += 1;
        let rest = code.get(at..).unwrap_or_default();
        let op = match byte {
            0x00..=0x7F => Op::Number(f64::from(byte) - 64.),
            0x80 => {
                at += 4;
                let bytes = rest.first_chunk().copied();
                bytes.map_or(Op::Other, |b| Op::Number(f32::from_le_bytes(b).into()))
            }
            0x81 => {
                at += 8;
                let bytes = rest.first_chunk().copied();
                bytes.map_or(Op::Other, |b| Op::Number(f64::from_le_bytes(b)))
            }
            0x82 => {
                at += 4;
                let bytes = rest.first_chunk().copied();
                bytes.map_or(Op::Other, |b| Op::Number(i32::from_le_bytes(b).into()))
            }
            0x84..=0x8A => Op::Call(byte - 0x84),
            0x8C => Op::Binary(Binary::Add),
            0x8D => Op::Negate,
            0x8E => Op::Binary(Binary::Subtract),
            0x8F => Op::Binary(Binary::Multiply),
            0x90 => Op::Binary(Binary::Divide),
            // Rolls are told apart by `1 <= roll <= 7`, `8 <= roll <= 20`, …:
            // those two count the number itself, the two above don't.
            0x91 => Op::Binary(Binary::Less),
            0x92 => Op::Binary(Binary::Greater),
            0x93 => Op::Binary(Binary::AtMost),
            0x94 => Op::Binary(Binary::AtLeast),
            0x95 => Op::Binary(Binary::Equal),
            0x96 => Op::Binary(Binary::NotEqual),
            0x98 => Op::Binary(Binary::And),
            0x99 => Op::Binary(Binary::Or),
            0x9A => Op::Not,
            0xA1 => break,
            0xA5 => {
                let text = rest.as_chunks::<2>().0;
                let end = text.iter().position(|unit| *unit == [0, 0]);
                at += end.map_or(rest.len(), |end| end * 2 + 2);
                Op::Other
            }
            0xA6 | 0xB7 => continue,
            0xA7..=0xAE => Op::Store(byte - 0xA7),
            0xAF..=0xB6 => Op::Load(byte - 0xAF),
            0xB8 => Op::Argument,
            0xB9 => Op::CallResult,
            0xBA => Op::CallOngoing,
            _ => Op::Other,
        };
        out.push(op);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_numbers_calls_and_comparisons() {
        // f7001() > 4.5
        let mut code = vec![0x82, 0x59, 0x1B, 0, 0, 0x84, 0x80];
        code.extend(4.5f32.to_le_bytes());
        code.extend([0x92, 0xA1, 0x41]);
        let expected = [
            Op::Number(7001.),
            Op::Call(0),
            Op::Number(4.5),
            Op::Binary(Binary::Greater),
        ];
        assert_eq!(operations(&code), expected);
    }

    #[test]
    fn a_range_counts_both_its_ends() {
        // f1(0) >= 8 && f1(0) <= 20
        let roll = [0x41, 0x40, 0x85];
        let code = [&roll[..], &[0x48, 0x94], &roll, &[0x54, 0x93, 0x98]].concat();
        let ops = operations(&code);
        assert_eq!(ops[4], Op::Binary(Binary::AtLeast));
        assert_eq!(ops[9], Op::Binary(Binary::AtMost));
    }

    #[test]
    fn cut_short_numbers_and_text_are_unknown_values() {
        assert_eq!(operations(&[0x82, 1]), [Op::Other]);
        let text = [0xA5, b'a', 0, 0, 0, 0x41, 0xA1];
        assert_eq!(operations(&text), [Op::Other, Op::Number(1.)]);
        assert_eq!(operations(&[0xA5, b'a']), [Op::Other]);
    }
}
