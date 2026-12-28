//! Conditions and arguments as a tree, without what the bytecode needs to say
//! and a reader doesn't: `(f5000() != 0) != 0` is just `f5000()`.
use veyveytool_esd::{Binary, Op, decompile, operations};
use veyveytool_fight::outline::query_name;

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Number(f64),
    /// Text, and anything nobody can read.
    Text(String),
    /// Asks the game.
    Query(u32, Vec<Expr>),
    /// What the group was given.
    Argument(Box<Expr>),
    /// What the group that was run returned.
    Result,
    /// Whether that group is over.
    Finished,
    /// Whether it is over and returned this, while other things are looked at.
    Returned(Box<Expr>),
    /// What an earlier question kept, if nothing says what that was.
    Kept(u8),
    Negate(Box<Expr>),
    Not(Box<Expr>),
    All(Vec<Expr>),
    Any(Vec<Expr>),
    /// A sum or a comparison.
    Binary(Binary, Box<(Expr, Expr)>),
}

/// What the questions of a state keep for those after them.
pub(crate) type Registers = [Option<Expr>; 8];

/// What the game answers with a number, though nobody knows what it is. All
/// other unknown questions are only ever checked for yes or no.
const NUMBERS: [u32; 25] = [
    5051, 5073, 5074, 5075, 5090, 5101, 5208, 5660, 5661, 5662, 5663, 5664, 5902, 5913, 6001, 6008,
    7009, 7012, 7015, 7017, 7023, 7094, 7110, 7321, 5200,
];
/// The distance to the target, which has a name of its own everywhere.
pub(crate) const DISTANCE: u32 = 7001;
pub(crate) const HP: u32 = 5200;
const ANGLE_BETWEEN: u32 = 7003;
const DISTANCE_BETWEEN: u32 = 7018;
/// How long it has been in the state.
pub(crate) const STATE_TIME: u32 = 3;
pub(crate) const ROLL: u32 = 1;
/// A number between two others, a new one each time.
const RANDOM: u32 = 4;
pub(crate) const TIMER: u32 = 2;
pub(crate) const COUNTER: u32 = 5900;

impl Expr {
    /// The value of `code`. Questions it keeps are put in the place of what
    /// reads them later.
    pub(crate) fn read(code: &[u8], registers: &mut Registers) -> Self {
        let text = || Self::Text(decompile(code));
        let mut stack: Vec<Self> = Vec::new();
        for op in operations(code) {
            let value = match op {
                Op::Number(number) => Self::Number(number),
                Op::Call(count) => {
                    let Some(at) = stack.len().checked_sub(count.into()) else {
                        return text();
                    };
                    let args = stack.split_off(at);
                    let Some(Self::Number(id)) = stack.pop() else {
                        return text();
                    };
                    Self::Query(id as u32, args)
                }
                Op::Binary(op) => {
                    let (Some(right), Some(left)) = (stack.pop(), stack.pop()) else {
                        return text();
                    };
                    binary(op, left, right)
                }
                Op::Negate => match stack.pop() {
                    Some(Self::Number(number)) => Self::Number(-number),
                    Some(value) => Self::Negate(value.into()),
                    None => return text(),
                },
                Op::Not => match stack.pop() {
                    Some(value) => value.truth().opposite(),
                    None => return text(),
                },
                Op::Store(register) => {
                    registers[usize::from(register) % 8] = stack.last().cloned();
                    continue;
                }
                Op::Load(register) => registers[usize::from(register) % 8]
                    .clone()
                    .unwrap_or(Self::Kept(register)),
                Op::Argument => match stack.pop() {
                    Some(index) => Self::Argument(index.into()),
                    None => return text(),
                },
                Op::CallResult => Self::Result,
                // Only ever compared with the result.
                Op::CallOngoing => Self::Kept(ONGOING),
                Op::Other => return text(),
            };
            stack.push(value);
        }
        match <[Self; 1]>::try_from(stack) {
            Ok([value]) => value,
            Err(_) => text(),
        }
    }

    pub(crate) fn number(&self) -> Option<f64> {
        match self {
            Self::Number(number) => Some(*number),
            _ => None,
        }
    }

    /// Whether it is a yes or a no.
    pub fn is_fact(&self) -> bool {
        match self {
            Self::Not(_) | Self::All(_) | Self::Any(_) | Self::Finished | Self::Returned(_) => true,
            Self::Binary(op, _) => compares(*op),
            Self::Query(id, _) => !answers_number(*id),
            _ => false,
        }
    }

    /// The same as a condition: a number counts unless it is 0.
    pub(crate) fn truth(self) -> Self {
        match self {
            Self::Number(number) => Self::Number(f64::from(number != 0.)),
            value if value.is_fact() => value,
            value => Self::Binary(Binary::NotEqual, Box::new((value, Self::Number(0.)))),
        }
    }

    pub(crate) fn is_always(&self) -> bool {
        match self {
            Self::Number(number) => *number != 0.,
            // Whether the state has begun.
            Self::Binary(Binary::Greater, sides) => {
                matches!(&**sides, (Self::Query(STATE_TIME, _), Self::Number(0.)))
            }
            _ => false,
        }
    }

    pub(crate) fn is_never(&self) -> bool {
        matches!(self, Self::Number(0.))
    }

    /// The opposite of a condition.
    pub(crate) fn opposite(self) -> Self {
        fn turns(part: &Expr) -> bool {
            match part {
                Expr::Not(_) => true,
                Expr::Binary(op, _) => turned(*op).is_some(),
                _ => false,
            }
        }
        match self {
            Self::Number(number) => Self::Number(f64::from(number == 0.)),
            Self::Not(value) => *value,
            Self::Binary(op, sides) => match turned(op) {
                Some(op) => Self::Binary(op, sides),
                None => Self::Not(Self::Binary(op, sides).into()),
            },
            Self::All(parts) if parts.iter().all(turns) => {
                any(parts.into_iter().map(Self::opposite))
            }
            Self::Any(parts) if parts.iter().all(turns) => {
                all(parts.into_iter().map(Self::opposite))
            }
            value => Self::Not(value.into()),
        }
    }

    /// Every part of it, itself first.
    pub(crate) fn visit(&self, look: &mut impl FnMut(&Self)) {
        look(self);
        match self {
            Self::Query(_, parts) | Self::All(parts) | Self::Any(parts) => {
                parts.iter().for_each(|part| part.visit(look));
            }
            Self::Argument(part) | Self::Negate(part) | Self::Not(part) | Self::Returned(part) => {
                part.visit(look);
            }
            Self::Binary(_, sides) => {
                sides.0.visit(look);
                sides.1.visit(look);
            }
            _ => {}
        }
    }

    /// What has to hold together.
    pub(crate) fn together(&self) -> &[Self] {
        match self {
            Self::All(parts) => parts,
            part => std::slice::from_ref(part),
        }
    }

    /// Whether asking it again may give another answer.
    pub(crate) fn rolls(&self) -> bool {
        let mut rolls = false;
        self.visit(&mut |part| rolls |= matches!(part, Self::Query(RANDOM, _)));
        rolls
    }

    pub(crate) fn has(&self, part: &Self) -> bool {
        let mut found = false;
        self.visit(&mut |it| found |= it == part);
        found
    }
}

/// [`Expr::Kept`] for the mark of a group that still runs.
const ONGOING: u8 = u8::MAX;

pub(crate) fn compares(op: Binary) -> bool {
    use Binary::*;
    matches!(op, AtMost | AtLeast | Less | Greater | Equal | NotEqual)
}

fn turned(op: Binary) -> Option<Binary> {
    use Binary::*;
    Some(match op {
        AtMost => Greater,
        AtLeast => Less,
        Less => AtLeast,
        Greater => AtMost,
        Equal => NotEqual,
        NotEqual => Equal,
        _ => return None,
    })
}

pub(crate) fn sum(op: Binary, left: f64, right: f64) -> Option<f64> {
    Some(match op {
        Binary::Add => left + right,
        Binary::Subtract => left - right,
        Binary::Multiply => left * right,
        Binary::Divide if right != 0. => left / right,
        _ => return None,
    })
}

fn binary(op: Binary, left: Expr, right: Expr) -> Expr {
    use Binary::*;
    match (op, &left, &right) {
        (And, ..) => return all([left.truth(), right.truth()]),
        (Or, ..) => return any([left.truth(), right.truth()]),
        (NotEqual, Expr::Result, Expr::Kept(ONGOING)) => return Expr::Finished,
        (Equal, Expr::Result, Expr::Kept(ONGOING)) => return Expr::Not(Expr::Finished.into()),
        // Every answer is compared with 0 or 1.
        (Equal | NotEqual, fact, Expr::Number(answer))
            if fact.is_fact() && [0., 1.].contains(answer) =>
        {
            return match (op == Equal) == (*answer == 1.) {
                true => left,
                false => left.opposite(),
            };
        }
        (_, Expr::Number(a), Expr::Number(b)) => {
            if let Some(number) = sum(op, *a, *b) {
                return Expr::Number(number);
            }
        }
        // `x + 1 == 2`, a place counted from 1.
        (_, Expr::Binary(Add, sides), Expr::Number(limit)) if compares(op) => {
            if let (value, Expr::Number(more)) = &**sides {
                return Expr::Binary(op, Box::new((value.clone(), Expr::Number(limit - more))));
            }
        }
        _ => {}
    }
    Expr::Binary(op, Box::new((left, right)))
}

/// A question for a number, not less and not more than that: it is that.
fn exactly(a: &Expr, b: &Expr) -> Option<Expr> {
    use Binary::*;
    match (a, b) {
        (Expr::Binary(AtLeast, a), Expr::Binary(AtMost, b))
        | (Expr::Binary(AtMost, a), Expr::Binary(AtLeast, b))
            if a == b && a.1.number().is_some() && !a.0.rolls() =>
        {
            Some(Expr::Binary(Equal, a.clone()))
        }
        _ => None,
    }
}

/// All of them, without what always holds.
pub(crate) fn all(parts: impl IntoIterator<Item = Expr>) -> Expr {
    let mut out: Vec<Expr> = Vec::new();
    for part in parts {
        match part {
            part if part.is_always() => {}
            part if part.is_never() => return part,
            Expr::All(parts) => out.extend(parts),
            part if out.contains(&part) => {}
            part => match out
                .iter_mut()
                .find_map(|it| Some((exactly(it, &part)?, it)))
            {
                Some((exact, it)) => *it = exact,
                None => out.push(part),
            },
        }
    }
    one(out, 1., Expr::All)
}

/// `when` where all of `known` is known to hold already.
pub(crate) fn given(when: Expr, known: &[Expr]) -> Expr {
    let parts = when.together().iter();
    let news: Vec<Expr> = parts.filter(|it| !known.contains(it)).cloned().collect();
    match news.is_empty() {
        true => when,
        false => all(news),
    }
}

/// Any of them, without what never holds.
pub(crate) fn any(parts: impl IntoIterator<Item = Expr>) -> Expr {
    let mut out: Vec<Expr> = Vec::new();
    for part in parts {
        match part {
            part if part.is_never() => {}
            part if part.is_always() => return part,
            Expr::Any(parts) => out.extend(parts),
            part if out.contains(&part) => {}
            part => out.push(part),
        }
    }
    // Each roll is another one: how often it is asked matters.
    if out.iter().any(Expr::rolls) {
        return one(out, 0., Expr::Any);
    }
    // One of `a` and `not a` always holds.
    let turned = |part: &Expr| match part {
        Expr::Not(_) | Expr::Binary(..) => out.contains(&part.clone().opposite()),
        _ => false,
    };
    if out.iter().any(turned) {
        return Expr::Number(1.);
    }
    // `a and b or a` is `a`.
    let within = |more: &Expr, less: &Expr| {
        let (more, less) = (more.together(), less.together());
        less.len() < more.len() && less.iter().all(|part| more.contains(part))
    };
    let mut out: Vec<Expr> = (out.iter())
        .filter(|part| !out.iter().any(|other| within(part, other)))
        .cloned()
        .collect();
    // `a and b or a and c` is `a and (b or c)`.
    let common: Vec<Expr> = match out.as_slice() {
        [first, rest @ ..] if !rest.is_empty() => {
            let shared = |part: &&Expr| rest.iter().all(|it| it.together().contains(part));
            first.together().iter().filter(shared).cloned().collect()
        }
        _ => Vec::new(),
    };
    if common.is_empty() {
        return one(out, 0., Expr::Any);
    }
    for part in &mut out {
        let own = part.together().iter().filter(|it| !common.contains(it));
        *part = all(own.cloned().collect::<Vec<_>>());
    }
    all(common.into_iter().chain([any(out)]))
}

fn one(parts: Vec<Expr>, none: f64, several: fn(Vec<Expr>) -> Expr) -> Expr {
    match <[Expr; 1]>::try_from(parts) {
        Ok([part]) => part,
        Err(parts) if parts.is_empty() => Expr::Number(none),
        Err(parts) => several(parts),
    }
}

/// Whether the game answers with a number, not with yes or no.
fn answers_number(id: u32) -> bool {
    NUMBERS.contains(&id) || veyveytool_fight::outline::answers_number(id) || id == DISTANCE
}

/// What a question is called: its number only where nobody knows what it asks.
pub(crate) fn query(id: u32) -> String {
    match id {
        DISTANCE => "DistanceToTarget".into(),
        HP => "Hp".into(),
        ANGLE_BETWEEN => "TargetAngleBetween".into(),
        DISTANCE_BETWEEN => "TargetDistanceBetween".into(),
        // Shares its words with another one.
        5909 => format!("SpawnFlag{id}"),
        id => query_name(id).unwrap_or_else(|| format!("f{id}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(id: i32) -> Vec<u8> {
        [&[0x82][..], &id.to_le_bytes(), &[0x84]].concat()
    }

    fn read(code: &[u8]) -> Expr {
        Expr::read(code, &mut Registers::default())
    }

    const fn n(number: i8) -> u8 {
        (number + 64) as u8
    }

    #[test]
    fn answers_are_not_compared_with_yes_and_no() {
        let fact = Expr::Query(5000, vec![]);
        let not = Expr::Not(fact.clone().into());
        assert_eq!(read(&[&ask(5000)[..], &[n(0), 0x96]].concat()), fact);
        assert_eq!(read(&[&ask(5000)[..], &[n(1), 0x96]].concat()), not);
        // (distance >= 5) != 1
        let near = [&ask(7001)[..], &[n(5), 0x94, n(1), 0x96]].concat();
        let distance = Expr::Query(7001, vec![]);
        assert_eq!(
            read(&near),
            Expr::Binary(Binary::Less, Box::new((distance, Expr::Number(5.))))
        );
        // A number that isn't 0 is more than a yes.
        let one = read(&[&ask(5008)[..], &[n(1), 0x95]].concat());
        assert!(matches!(one, Expr::Binary(Binary::Equal, _)));
    }

    #[test]
    fn what_was_kept_stands_where_it_is_read() {
        let mut registers = Registers::default();
        let first = [&ask(5008)[..], &[0xA7, n(1), 0x95]].concat();
        Expr::read(&first, &mut registers);
        let second = Expr::read(&[0xAF, n(2), 0x95], &mut registers);
        let hits = Expr::Query(5008, vec![]);
        assert_eq!(
            second,
            Expr::Binary(Binary::Equal, Box::new((hits, Expr::Number(2.))))
        );
        assert_eq!(read(&[0xB0]), Expr::Kept(1));
    }

    #[test]
    fn conditions_say_nothing_twice() {
        let [a, b, c] = [5000, 5001, 5002].map(|id| Expr::Query(id, vec![]));
        let both = |x: &Expr, y: &Expr| all([x.clone(), y.clone()]);
        assert_eq!(any([both(&a, &b), b.clone()]), b);
        let shared = any([both(&a, &b), both(&c, &a)]);
        assert_eq!(shared, all([a, any([b, c])]));
        // 10 <= members <= 10
        let members = [&ask(5700)[..], &[n(10)]].concat();
        let code = [&members[..], &[0x94], &members, &[0x93, 0x98]].concat();
        assert!(matches!(read(&code), Expr::Binary(Binary::Equal, _)));
        let random = Expr::Query(RANDOM, vec![Expr::Number(3.), Expr::Number(5.)]);
        let late = |fact| all([fact, random.clone().truth()]);
        let [a, b] = [5000, 5001].map(|id| Expr::Query(id, vec![]));
        assert!(matches!(any([late(a), late(b)]), Expr::Any(_)));
    }

    #[test]
    fn opposites_have_no_not_where_they_can() {
        let far = Expr::Binary(
            Binary::AtLeast,
            Box::new((Expr::Query(7001, vec![]), Expr::Number(5.))),
        );
        let fact = Expr::Query(5000, vec![]);
        let not = Expr::Not(fact.clone().into());
        let both = all([far.clone(), not.clone()]);
        assert_eq!(both.opposite(), any([far.clone().opposite(), fact.clone()]));
        let both = all([far.clone(), fact.clone()]);
        assert_eq!(both.clone().opposite(), Expr::Not(both.into()));
        assert_eq!(all([Expr::Number(1.), fact.clone()]), fact);
        assert!(any([fact, Expr::Number(1.)]).is_always());
    }
}
