//! The same code the way people write it: no empty branches, no `else` after a
//! branch that is left, loops with their condition in front or at the end.
use crate::expr::{Expr, any, given};
use crate::structure::{Arm, Block, Kind, Stat};
use std::collections::{BTreeMap, BTreeSet};

/// So few lines up to a `return` are written again instead of jumped to.
const ENDING: usize = 3;
/// Lines that may stay in an `else` though the branch before it is left.
const SHORT: usize = 2;

/// `ends` says what does nothing at the end of the function: it is over there
/// anyway.
pub(crate) fn tidy(mut block: Block, ends: impl Fn(&Kind) -> bool) -> Block {
    // What is jumped to may itself end with such a jump.
    for _ in 0..3 {
        let mut endings = BTreeMap::new();
        find_endings(&block, &mut endings);
        if !copy_endings(&mut block, &endings) {
            break;
        }
    }
    // Code nothing leads to any more may have been the only one with a jump.
    loop {
        let jumps = jumps(&block);
        drop_labels(&mut block, &jumps);
        block = clean(block);
        if self::jumps(&block) == jumps {
            break;
        }
    }
    drop_ends(&mut block, &ends);
    let mut block = clean(block);
    drop_results(&mut block, false);
    block
}

/// Whether what the group called before returned is looked at in there.
fn looks(block: &[Stat]) -> bool {
    let mut found = false;
    let mut look = |when: &Expr| {
        when.visit(&mut |part| found |= matches!(part, Expr::Result));
    };
    each(block, &mut |stat| match &stat.kind {
        Kind::If { arms, .. } => arms.iter().for_each(|arm| look(&arm.when)),
        Kind::Until { when, .. }
        | Kind::While { when, .. }
        | Kind::Repeat { until: when, .. }
        | Kind::Return(Some(when)) => look(when),
        _ => {}
    });
    found
}

/// Keeps a result only where something looks at it: in what follows, or
/// `after` the block.
fn drop_results(block: &mut Block, after: bool) {
    for at in (0..block.len()).rev() {
        let (stats, rest) = block.split_at_mut(at + 1);
        let Some(stat) = stats.last_mut() else {
            continue;
        };
        let after = after || looks(rest);
        match &mut stat.kind {
            Kind::Call { result, .. } => *result &= after,
            Kind::Repeat { body, until } => {
                let mut asks = after;
                until.visit(&mut |part| asks |= matches!(part, Expr::Result));
                drop_results(body, asks);
            }
            _ => inside_mut(stat, &mut |block| drop_results(block, after)),
        }
    }
}

fn jumps(block: &Block) -> BTreeSet<i64> {
    let mut jumps = BTreeSet::new();
    each(block, &mut |stat| {
        if let Kind::Goto(to) = stat.kind {
            jumps.insert(to);
        }
    });
    jumps
}

/// The few lines from a label to where the function is left or jumps on.
fn find_endings(block: &Block, endings: &mut BTreeMap<i64, Block>) {
    for (at, stat) in block.iter().enumerate() {
        if let Kind::Label(id) = stat.kind {
            let rest = block[at + 1..].iter();
            let rest = rest.filter(|stat| !matches!(stat.kind, Kind::Label(_)));
            let mut lines = Block::new();
            for stat in rest.take(ENDING) {
                lines.push(stat.clone());
                match stat.kind {
                    Kind::Return(_) => {
                        endings.insert(id, lines);
                        break;
                    }
                    Kind::Goto(to) if to != id => {
                        endings.insert(id, lines);
                        break;
                    }
                    Kind::Do(_) | Kind::Call { .. } | Kind::Until { .. } => {}
                    _ => break,
                }
            }
        }
        inside(stat, &mut |block| find_endings(block, endings));
    }
}

/// Whether there was a jump to one of them.
fn copy_endings(block: &mut Block, endings: &BTreeMap<i64, Block>) -> bool {
    let mut found = false;
    let mut out = Block::with_capacity(block.len());
    for mut stat in block.drain(..) {
        if let Kind::Goto(to) = stat.kind
            && let Some(lines) = endings.get(&to)
        {
            out.extend(lines.iter().cloned());
            found = true;
            continue;
        }
        inside_mut(&mut stat, &mut |block| {
            found |= copy_endings(block, endings)
        });
        out.push(stat);
    }
    *block = out;
    found
}

/// The blocks in a statement.
fn inside(stat: &Stat, look: &mut dyn FnMut(&Block)) {
    match &stat.kind {
        Kind::If {
            arms, otherwise, ..
        } => {
            arms.iter().for_each(|arm| look(&arm.body));
            look(otherwise);
        }
        Kind::While { body, .. } | Kind::Repeat { body, .. } => look(body),
        _ => {}
    }
}

fn inside_mut(stat: &mut Stat, change: &mut dyn FnMut(&mut Block)) {
    match &mut stat.kind {
        Kind::If {
            arms, otherwise, ..
        } => {
            arms.iter_mut().for_each(|arm| change(&mut arm.body));
            change(otherwise);
        }
        Kind::While { body, .. } | Kind::Repeat { body, .. } => change(body),
        _ => {}
    }
}

/// Every statement, from the outside in.
pub(crate) fn each(block: &[Stat], look: &mut dyn FnMut(&Stat)) {
    for stat in block {
        look(stat);
        inside(stat, &mut |block| each(block, look));
    }
}

fn drop_labels(block: &mut Block, jumps: &BTreeSet<i64>) {
    block.retain(|stat| !matches!(stat.kind, Kind::Label(id) if !jumps.contains(&id)));
    for stat in block {
        inside_mut(stat, &mut |block| drop_labels(block, jumps));
    }
}

/// Whether what follows is never reached from its end.
fn leaves(block: &Block) -> bool {
    match block.last().map(|stat| &stat.kind) {
        Some(Kind::Break | Kind::Goto(_) | Kind::Return(_) | Kind::Forever(_)) => true,
        Some(Kind::If {
            waits,
            arms,
            otherwise,
        }) => arms.iter().all(|arm| leaves(&arm.body)) && (waits.is_some() || leaves(otherwise)),
        Some(Kind::While { when, body }) => when.is_always() && !breaks(body),
        _ => false,
    }
}

fn has_label(block: &Block) -> bool {
    let mut found = false;
    each(block, &mut |stat| {
        found |= matches!(stat.kind, Kind::Label(_))
    });
    found
}

fn lines(block: &Block) -> usize {
    let mut count = 0;
    each(block, &mut |_| count += 1);
    count
}

fn clean(block: Block) -> Block {
    let mut out = Block::with_capacity(block.len());
    for stat in block {
        // Nothing gets there.
        if leaves(&out) && !has_label(&vec![stat.clone()]) {
            continue;
        }
        clean_stat(stat, &mut out);
    }
    out
}

fn clean_stat(stat: Stat, out: &mut Block) {
    let Stat {
        state,
        enters,
        kind,
    } = stat;
    let add = |kind, out: &mut Block| {
        out.push(Stat {
            state,
            enters,
            kind,
        });
    };
    match kind {
        Kind::If {
            waits,
            arms,
            otherwise,
        } => {
            let clean_arm = |arm: Arm| Arm {
                body: clean(arm.body),
                ..arm
            };
            let arms = arms.into_iter().map(clean_arm).collect();
            let otherwise = clean(otherwise);
            match waits {
                Some(during) => {
                    let mut arms = join_alike(arms);
                    // Nothing to choose from.
                    if arms.len() == 1
                        && let Some(arm) = arms.pop()
                    {
                        let when = arm.when;
                        add(Kind::Until { during, when }, out);
                        out.extend(arm.body);
                        return;
                    }
                    // Two are named where it waits, more only below that.
                    if let [first, second] = arms.as_mut_slice() {
                        let when = any([first.when.clone(), second.when.clone()]);
                        // What both ask for holds after the wait.
                        let mut known = first.when.together().to_vec();
                        known.retain(|it| !it.rolls() && second.when.together().contains(it));
                        let first_asks = std::mem::replace(&mut first.when, Expr::Number(0.));
                        first.when = given(first_asks, &known);
                        add(Kind::Until { during, when }, out);
                        let otherwise = arms.pop().map_or_else(Block::new, |arm| arm.body);
                        choice(state, Choice { arms, otherwise }, false, out);
                        return;
                    }
                    let waits = Some(during);
                    let otherwise = Block::new();
                    add(
                        Kind::If {
                            waits,
                            arms,
                            otherwise,
                        },
                        out,
                    );
                }
                None => choice(state, Choice { arms, otherwise }, enters, out),
            }
        }
        Kind::While { when, body } => {
            let body = clean(body);
            add(as_loop(when, body), out);
        }
        Kind::Repeat { body, until } => {
            let body = clean(body);
            add(Kind::Repeat { body, until }, out);
        }
        kind => add(kind, out),
    }
}

fn choice(state: i64, mut choice: Choice, enters: bool, out: &mut Block) {
    choice.clean();
    let then = choice.split();
    let Choice { arms, otherwise } = choice;
    // Asked for nothing.
    if arms.is_empty() {
        out.extend(otherwise);
    } else {
        out.push(Stat {
            state,
            enters,
            kind: Kind::If {
                waits: None,
                arms,
                otherwise,
            },
        });
    }
    out.extend(then);
}

fn join_alike(arms: Vec<Arm>) -> Vec<Arm> {
    let mut out: Vec<Arm> = Vec::with_capacity(arms.len());
    for arm in arms {
        match out.last_mut() {
            Some(last) if last.body == arm.body && !has_label(&arm.body) => {
                let when = std::mem::replace(&mut last.when, Expr::Number(0.));
                last.when = any([when, arm.when]);
            }
            _ => out.push(arm),
        }
    }
    out
}

struct Choice {
    arms: Vec<Arm>,
    otherwise: Block,
}

impl Choice {
    fn clean(&mut self) {
        self.arms = join_alike(std::mem::take(&mut self.arms));
        // `else` that only asks on.
        while let [
            Stat {
                kind: Kind::If { waits: None, .. },
                ..
            },
        ] = self.otherwise.as_slice()
        {
            let Some(Stat {
                kind: Kind::If {
                    arms, otherwise, ..
                },
                ..
            }) = self.otherwise.pop()
            else {
                unreachable!("just looked at it");
            };
            self.arms.extend(arms);
            self.arms = join_alike(std::mem::take(&mut self.arms));
            self.otherwise = otherwise;
        }
        // Asked for nothing: it does the same without it.
        while !has_label(&self.otherwise)
            && self
                .arms
                .last()
                .is_some_and(|arm| arm.body == self.otherwise)
        {
            self.arms.pop();
        }
        // Only the other answer does something.
        if let [arm] = self.arms.as_mut_slice()
            && arm.body.is_empty()
        {
            arm.when = std::mem::replace(&mut arm.when, Expr::Number(0.)).opposite();
            arm.body = std::mem::take(&mut self.otherwise);
        }
        // The branch that is left comes first.
        if let [arm] = self.arms.as_mut_slice()
            && !leaves(&arm.body)
            && leaves(&self.otherwise)
            && lines(&self.otherwise) <= SHORT
        {
            arm.when = std::mem::replace(&mut arm.when, Expr::Number(0.)).opposite();
            std::mem::swap(&mut arm.body, &mut self.otherwise);
        }
    }

    /// What needs no `else`, as every branch before it is left.
    fn split(&mut self) -> Block {
        let left = self.arms.iter().all(|arm| leaves(&arm.body));
        match left && !self.arms.is_empty() && lines(&self.otherwise) > SHORT {
            true => std::mem::take(&mut self.otherwise),
            false => Block::new(),
        }
    }
}

/// Whether the loop is left from inside of `block`, not counting loops in it.
fn breaks(block: &Block) -> bool {
    block.iter().any(|stat| match &stat.kind {
        Kind::Break => true,
        Kind::If {
            arms, otherwise, ..
        } => arms.iter().any(|arm| breaks(&arm.body)) || breaks(otherwise),
        _ => false,
    })
}

/// `while true` with the condition where it is asked first or last.
fn as_loop(when: Expr, mut body: Block) -> Kind {
    if !when.is_always() {
        return Kind::While { when, body };
    }
    // `if … then break else … end` at the start.
    let first = body.first_mut().map(|stat| &mut stat.kind);
    if let Some(Kind::If {
        waits: None,
        arms,
        otherwise,
    }) = first
        && let [arm] = arms.as_slice()
        && matches!(arm.body.as_slice(), [stat] if stat.kind == Kind::Break)
    {
        let rest = std::mem::take(otherwise);
        body.splice(1..1, rest);
    }
    let only_leaves = |stat: &Stat| match &stat.kind {
        Kind::If {
            waits: None,
            arms,
            otherwise,
        } if otherwise.is_empty() => match arms.as_slice() {
            [arm] => matches!(
                arm.body.as_slice(),
                [Stat {
                    kind: Kind::Break,
                    ..
                }]
            )
            .then(|| arm.when.clone()),
            _ => None,
        },
        _ => None,
    };
    if body.len() > 1
        && let Some(until) = body.first().and_then(only_leaves)
    {
        let first = body.remove(0);
        // The state begins with what follows then.
        if let Some(next) = body.first_mut() {
            next.enters |= first.enters && next.state == first.state;
        }
        let when = until.opposite();
        return Kind::While { when, body };
    }
    if body.len() > 1
        && let Some(until) = body.last().and_then(only_leaves)
    {
        body.pop();
        return Kind::Repeat { body, until };
    }
    Kind::While { when, body }
}

/// Leaves out what `ends` the function where it is over anyway.
fn drop_ends(block: &mut Block, ends: &impl Fn(&Kind) -> bool) {
    match block.last_mut().map(|stat| &mut stat.kind) {
        Some(Kind::If {
            arms, otherwise, ..
        }) => {
            for arm in arms {
                drop_ends(&mut arm.body, ends);
            }
            drop_ends(otherwise, ends);
        }
        Some(kind) if ends(kind) => {
            block.pop();
        }
        _ => {}
    }
}
