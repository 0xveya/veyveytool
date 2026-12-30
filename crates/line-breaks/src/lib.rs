//! Finds where a line of text may break, by the rules of Unicode 17
//! ([UAX #14](https://www.unicode.org/reports/tr14/)) as GPUI has them from ICU.
//! Scripts that need a dictionary, like Thai, only break at spaces, and those of
//! Indonesia are treated like the Latin one.

/// What the rules know about letters. ICU has more of them; those that behave
/// the same are one here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Class {
    /// Letters, and what nothing is known about.
    Al,
    /// Dashes that a line may end or begin with.
    B2,
    /// What a line may end with, like tabs and dashes.
    Ba,
    /// What a line may begin with.
    Bb,
    /// Has to end a line, like CR, LF and NL.
    Bk,
    Cb,
    Cl,
    /// Belongs to the letter before.
    Cm,
    Cp,
    Cr,
    Eb,
    Em,
    /// Emoji that don't exist yet.
    En,
    Ex,
    Gl,
    H2,
    H3,
    /// The real hyphen, and the one everybody uses.
    Hh,
    Hy,
    Hl,
    Id,
    In,
    Is,
    Jl,
    Jt,
    Jv,
    Lf,
    Ns,
    Nu,
    Op,
    /// Those of East Asia, which are as wide as its letters.
    Ow,
    Po,
    Pr,
    /// Quotes: any, those that open and those that close.
    Qu,
    Qi,
    Qf,
    Ri,
    Sp,
    Sy,
    Wj,
    Zw,
    Zj,
}

use Class::*;

/// All of them, by their number.
const CLASSES: [Class; 42] = [
    Al, B2, Ba, Bb, Bk, Cb, Cl, Cm, Cp, Cr, Eb, Em, En, Ex, Gl, H2, H3, Hh, Hy, Hl, Id, In, Is, Jl,
    Jt, Jv, Lf, Ns, Nu, Op, Ow, Po, Pr, Qu, Qi, Qf, Ri, Sp, Sy, Wj, Zw, Zj,
];

/// For each run of the same class how long it is, seven bits a byte with the
/// lowest first, and the class. The rest are letters. A test writes it.
static RUNS: &[u8] = include_bytes!("classes.bin");

/// A letter with the marks on it.
#[derive(Clone, Copy)]
struct Letter {
    start: usize,
    class: Class,
    /// Whether it ends with a joiner, which holds on to what follows.
    joins: bool,
}

/// Every place where the next line may begin, and the end of the text.
pub fn line_breaks(text: &str) -> impl Iterator<Item = usize> {
    let letters = letters(text);
    let end = letters.last().map(|_| text.len());
    let places = (1..letters.len()).filter_map(move |at| {
        let after = letters.get(at + 1).map(|letter| letter.class);
        let is_break = may_break(&letters[..at], letters[at].class, after);
        is_break.then_some(letters[at].start)
    });
    places.chain(end)
}

fn letters(text: &str) -> Vec<Letter> {
    let mut letters: Vec<Letter> = Vec::new();
    for (start, letter) in text.char_indices() {
        let mut class = class(letter);
        let joins = class == Zj;
        if matches!(class, Cm | Zj) {
            let before = letters.last_mut();
            let before = before.filter(|last| !matches!(last.class, Bk | Cr | Lf | Sp | Zw));
            if let Some(last) = before {
                last.joins = joins;
                continue;
            }
            class = Al;
        }
        letters.push(Letter {
            start,
            class,
            joins,
        });
    }
    letters
}

fn class(letter: char) -> Class {
    let mut left = letter as u32;
    let (mut length, mut shift) = (0, 0);
    let mut bytes = RUNS.iter();
    while let Some(&byte) = bytes.next() {
        length |= u32::from(byte & 0x7f) << shift;
        shift += 7;
        if byte & 0x80 != 0 {
            continue;
        }
        let Some(&class) = bytes.next() else { break };
        if left < length {
            return CLASSES[usize::from(class)];
        }
        left -= length;
        (length, shift) = (0, 0);
    }
    Al
}

/// Whether a line may end after `before`, the text up to there, and go on with
/// `b`. Where ICU makes Unicode's rules simpler, so does this.
fn may_break(before: &[Letter], b: Class, after: Option<Class>) -> bool {
    let [
        ..,
        Letter {
            class: a, joins, ..
        },
    ] = *before
    else {
        return false;
    };
    let mut earlier = before.iter().rev().map(|letter| letter.class);
    // The last one before the spaces, and the one before that.
    let solid = earlier.by_ref().find(|class| *class != Sp);
    let earlier = earlier.next();
    match (a, b) {
        // LB4 to LB7
        (Cr, Lf) => false,
        (Bk | Cr | Lf, _) => true,
        (_, Bk | Cr | Lf | Sp | Zw) => false,
        // LB8
        _ if solid == Some(Zw) => true,
        _ if joins => false,
        // LB11 to LB14
        (Wj | Gl, _) | (_, Wj | Cl | Cp | Ex | Sy) => false,
        (_, Gl) if !matches!(a, Sp | Ba | Hy | Hh) => false,
        _ if matches!(solid, Some(Op | Ow)) => false,
        // LB15
        _ if solid == Some(Qi)
            && matches!(
                earlier,
                None | Some(Bk | Cr | Lf | Sp | Zw | Gl | Op | Ow | Qu | Qi | Qf)
            ) =>
        {
            false
        }
        (_, Qf)
            if matches!(
                after,
                None | Some(
                    Bk | Cr | Lf | Sp | Zw | Gl | Wj | Cl | Qu | Qi | Qf | Cp | Ex | Is | Sy
                )
            ) =>
        {
            false
        }
        (_, Is) => false,
        // LB16 to LB18
        (_, Ns) if matches!(solid, Some(Cl | Cp)) => false,
        (_, B2) if solid == Some(B2) => false,
        (Sp, _) => true,
        // LB19, LB20
        (_, Qu | Qi | Qf) | (Qu | Qi | Qf, _) => false,
        (Cb, _) | (_, Cb) => true,
        // LB21, LB22
        (_, Ba | Hh | Hy | Ns | In) | (Bb, _) | (Sy, Hl) => false,
        (Hy | Hh, _) if earlier == Some(Hl) => false,
        // LB23, LB24
        (Al | Hl, Nu | Pr | Po | Al | Hl) | (Nu | Pr | Po, Al | Hl) => false,
        (Pr, Id | En | Eb | Em) | (Id | En | Eb | Em, Po) => false,
        // LB25
        (Cl | Cp | Nu, Po | Pr) | (Po | Pr, Op | Ow | Nu) | (Hy | Is | Sy | Nu, Nu) => false,
        // LB26, LB27
        (Jl, Jl | Jv | H2 | H3) | (Jv | H2, Jv | Jt) | (Jt | H3, Jt) => false,
        (Jl | Jv | Jt | H2 | H3, Po) | (Pr, Jl | Jv | Jt | H2 | H3) => false,
        // LB29, LB30
        (Is, Al | Hl) | (Al | Hl | Nu, Op) | (Cp, Al | Hl | Nu) => false,
        // LB30a: flags are two letters each
        (Ri, Ri) => {
            let flags = before.iter().rev();
            flags.take_while(|letter| letter.class == Ri).count() % 2 == 0
        }
        (Eb | En, Em) => false,
        _ => true,
    }
}

#[cfg(test)]
mod tests;
