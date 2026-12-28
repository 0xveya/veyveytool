//! Conditions, and the values `and` and `or` choose between.
//!
//! Each test ends in a jump. A chain of them is one condition when their
//! jumps only lead to each other, to one common place and to what follows.
use super::{MAX_DEPTH, Sim, Slot, Stat, StatKind, Step, Stop, Taken, fills, is_test, jump};
use crate::lua::{Binary, Expr, Unary};
use crate::op::{Ins, MAXSTACK, Op};

/// One test: it jumps to `target` when `value` is `when`, and otherwise goes
/// on at `next`.
struct Test {
    value: Expr,
    depth: usize,
    when: bool,
    target: usize,
    /// Where the code for this test starts.
    start: usize,
    next: usize,
    /// The register the value stays in for later, if any.
    kept: Option<usize>,
    /// The register it was read from, when that is the same one.
    own: bool,
}

pub(super) enum Chain {
    /// A value for this register, ready at `next`.
    Value {
        value: Taken,
        into: usize,
        next: usize,
    },
    /// `condition` holds at `next`; otherwise it goes on at `otherwise`.
    Condition {
        condition: Expr,
        next: usize,
        otherwise: usize,
    },
}

/// What a test inside a chain turned out to be.
enum Found {
    Test(Test),
    /// Part of a longer expression that goes on here.
    Value(usize),
}

/// Where a finished value leaves the chain.
const TRUE: usize = usize::MAX;
const FALSE: usize = usize::MAX - 1;

/// Jumps to `target` when `jumps` holds.
struct Node<T> {
    jumps: T,
    target: usize,
    start: usize,
    next: usize,
}

/// How two tests become one.
trait Join: Sized {
    /// Either of them jumps.
    fn either(self, second: Self) -> Self;
    /// The second one jumps, unless the first one skipped it.
    fn but_not(second: Self, first: Self) -> Self;
}

/// Only whether they do.
impl Join for () {
    fn either(self, (): ()) {}
    fn but_not((): (), (): ()) {}
}

impl Join for Expr {
    fn either(self, second: Self) -> Self {
        Expr::Binary(Binary::Or, Box::new((self, second)))
    }
    fn but_not(second: Self, first: Self) -> Self {
        Expr::Binary(Binary::And, Box::new((not(first), second)))
    }
}

/// Add a node and join it with the ones before where that makes one test.
fn push<T: Join>(nodes: &mut Vec<Node<T>>, node: Node<T>) {
    nodes.push(node);
    while let [before @ .., first, second] = nodes.as_slice() {
        let same = first.target == second.target;
        if first.next != second.start
            || !(same || first.target == second.next)
            || before.iter().any(|node| node.target == second.start)
        {
            return;
        }
        let (Some(second), Some(first)) = (nodes.pop(), nodes.pop()) else {
            return;
        };
        nodes.push(Node {
            jumps: if same {
                first.jumps.either(second.jumps)
            } else {
                T::but_not(second.jumps, first.jumps)
            },
            target: second.target,
            start: first.start,
            next: second.next,
        });
    }
}

/// The opposite, with `not` as far inside as it goes.
pub(super) fn not(value: Expr) -> Expr {
    match value {
        Expr::Unary(Unary::Not, value) => *value,
        Expr::Binary(Binary::Equal, sides) => Expr::Binary(Binary::Unequal, sides),
        Expr::Binary(Binary::Unequal, sides) => Expr::Binary(Binary::Equal, sides),
        Expr::Binary(op @ (Binary::And | Binary::Or), sides) => {
            let op = if op == Binary::And {
                Binary::Or
            } else {
                Binary::And
            };
            let (left, right) = *sides;
            Expr::Binary(op, Box::new((not(left), not(right))))
        }
        Expr::Bool(value) => Expr::Bool(!value),
        value => Expr::Unary(Unary::Not, Box::new(value)),
    }
}

impl Test {
    /// With what holds when it jumps.
    fn into_node(self) -> Node<Expr> {
        let node = self.node();
        Node {
            jumps: if self.when {
                self.value
            } else {
                not(self.value)
            },
            target: node.target,
            start: node.start,
            next: node.next,
        }
    }

    fn node(&self) -> Node<()> {
        Node {
            jumps: (),
            target: self.target,
            start: self.start,
            next: self.next,
        }
    }
}

/// Where a value that a chain chooses is ready.
struct Ready {
    /// Where the code of the last value starts.
    start: usize,
    /// Where the instructions for plain false and true are.
    pair: Option<usize>,
    /// Where the value is ready, and in which register.
    done: usize,
    into: usize,
}

impl Ready {
    /// The first of `tests` that has to do with the value: the ones before
    /// lead somewhere else.
    fn first(&self, tests: &[Test]) -> usize {
        let mut first = tests.len();
        for (at, test) in tests.iter().enumerate().rev() {
            let target = test.target;
            let later = &tests[at + 1..];
            let inside = target == self.start
                || target == self.done && test.kept == Some(self.into)
                || self
                    .pair
                    .is_some_and(|pair| target == pair || target == pair + 1)
                || later
                    .binary_search_by_key(&target, |test| test.start)
                    .is_ok();
            if !inside {
                break;
            }
            first = at;
        }
        first
    }

    /// The value put together from `tests` and the `last` one.
    fn value(&self, tests: Vec<Test>, last: Taken) -> Step<Taken> {
        let mut depth = last.1 + tests.len();
        let mut nodes = Vec::with_capacity(tests.len());
        for test in tests {
            depth = depth.max(test.depth + 1);
            let (when, kept) = (test.when, test.kept);
            let mut node = test.into_node();
            if node.target == self.done {
                // Only a value kept in the right place can skip the rest.
                if kept != Some(self.into) {
                    return Err(Stop::Statement);
                }
                node.target = if when { TRUE } else { FALSE };
            } else if let Some(pair) = self.pair {
                if node.target == pair {
                    node.target = FALSE;
                } else if node.target == pair + 1 {
                    node.target = TRUE;
                }
            }
            push(&mut nodes, node);
        }
        let (mut value, mut follows) = (last.0, self.start);
        while let Some(node) = nodes.pop() {
            if node.next != follows {
                return Err(Stop::Statement);
            }
            let (op, left) = match node.target {
                TRUE => (Binary::Or, node.jumps),
                FALSE => (Binary::And, not(node.jumps)),
                _ => return Err(Stop::Statement),
            };
            value = Expr::Binary(op, Box::new((left, value)));
            follows = node.start;
        }
        Ok((value, depth))
    }
}

impl Sim<'_> {
    /// Read the test at `pc` and everything that belongs to it, but nothing
    /// from `end` on.
    pub(super) fn chain(&mut self, pc: usize, end: usize) -> Step<Chain> {
        let ins = self.at(pc)?;
        if ins.op == Op::Test && ins.a != ins.b && self.is_step(ins.a) {
            // The value goes below others: in a variable.
            let top = if self.is_step(ins.b) {
                ins.b
            } else {
                self.top()
            };
            if ins.a < top {
                self.promote(ins.a, pc)?;
            }
        }
        let first = self.test(pc, pc)?;
        let floor = self.top();
        let outer = self.trying;
        self.trying = outer.or(Some(floor));
        let mut tests = vec![first];
        let filled = self.filled.clone();
        let found = (self.found.variables.len(), self.found.tables.len());
        let value = self.follow(&mut tests, floor, end);
        self.trying = outer;
        self.cut(floor);
        match value {
            Ok(Some((value, into, next))) => return Ok(Chain::Value { value, into, next }),
            Ok(None) | Err(Stop::Statement) => {}
            Err(broken) => return Err(broken),
        }
        // What was only tried didn't happen.
        self.filled = filled;
        self.found.variables.truncate(found.0);
        self.found.tables.truncate(found.1);
        // Nothing but a value is kept for later: it was a variable.
        if tests.first().is_some_and(|test| test.kept.is_some()) {
            let test = tests.swap_remove(0);
            if !test.own {
                return Err(Stop::Broken("a value that is chosen but not used"));
            }
            *self.slot(floor) = Slot::Value(test.value, test.depth);
            self.promote(floor, pc)?;
            return self.chain(pc, end);
        }
        if outer.is_some() {
            return Err(Stop::Statement);
        }
        if tests.len() == 1 {
            let test = tests.swap_remove(0);
            self.fill_again(pc, test.next, floor);
            return Ok(Chain::Condition {
                condition: if test.when {
                    not(test.value)
                } else {
                    test.value
                },
                next: test.next,
                otherwise: test.target,
            });
        }
        // The longest start of the chain that is one test. An empty `then`
        // jumps to where it goes on anyway.
        let mut nodes: Vec<Node<()>> = Vec::new();
        let mut length = 1;
        for (at, test) in tests.iter().take(MAX_DEPTH).enumerate() {
            if test.kept.is_some() {
                break;
            }
            push(&mut nodes, test.node());
            if let [node] = nodes.as_slice()
                && node.target != node.next
            {
                length = at + 1;
            }
        }
        // An empty block after it hands its jump on to what leads there.
        for at in (length..tests.len()).rev() {
            let next = tests[at].next;
            let Some(ins) = self.code.ins.get(next).filter(|ins| ins.op == Op::Jmp) else {
                continue;
            };
            let target = jump(ins, next);
            let mut nodes: Vec<Node<()>> = Vec::new();
            for test in &tests[..=at] {
                let mut node = test.node();
                if node.target == target {
                    node.target = next;
                }
                push(&mut nodes, node);
            }
            if let [node] = nodes.as_slice()
                && node.target != next
                && tests[..=at].iter().all(|test| test.kept.is_none())
            {
                length = at + 1;
                for test in tests[..length]
                    .iter_mut()
                    .filter(|test| test.target == target)
                {
                    test.target = next;
                }
                break;
            }
        }
        let mut nodes = Vec::new();
        for test in tests.into_iter().take(length) {
            push(&mut nodes, test.into_node());
        }
        match nodes.pop() {
            Some(node) if nodes.is_empty() => {
                self.fill_again(pc, node.next, floor);
                Ok(Chain::Condition {
                    condition: not(node.jumps),
                    next: node.next,
                    otherwise: node.target,
                })
            }
            _ => Err(Stop::Broken("a condition that doesn't come together")),
        }
    }

    /// Note what the code of a condition put in the registers above `floor`.
    fn fill_again(&mut self, start: usize, end: usize, floor: usize) {
        let code = self.code;
        for (pc, ins) in code.ins.iter().enumerate().take(end).skip(start) {
            if ins.a >= floor && fills(ins, ins.a) {
                if self.filled.len() <= ins.a {
                    self.filled.resize(ins.a + 1, usize::MAX);
                }
                self.filled[ins.a] = pc;
            }
        }
    }

    /// Read on after the first of `tests`. Gives the value if they choose
    /// one, the register it goes in and where the code goes on.
    fn follow(
        &mut self,
        tests: &mut Vec<Test>,
        floor: usize,
        end: usize,
    ) -> Step<Option<(Taken, usize, usize)>> {
        let Some(last) = tests.last() else {
            return Ok(None);
        };
        let mut pc = last.next;
        // Where the code since the last test starts.
        let mut start = pc;
        // Whether a test was just read.
        let mut tested = true;
        loop {
            if tested
                // The last comparison may itself be the value.
                && let Some(last) = tests.last()
                && last.target == pc + 1
                && let Some(into) = self.true_or_false(pc)
                && (into == floor || into < self.base)
            {
                let ready = Ready {
                    start: last.start,
                    pair: Some(pc),
                    done: pc + 2,
                    into,
                };
                let from = ready.first(&tests[..tests.len() - 1]);
                if from > 0 && into != floor {
                    return Ok(None);
                }
                let Some(last) = tests.pop() else {
                    return Ok(None);
                };
                start = tests.get(from).map_or(last.start, |test| test.start);
                let last = (last.depth, last.into_node().jumps);
                let choice = tests.split_off(from);
                let value = ready.value(choice, (last.1, last.0))?;
                if from == 0 {
                    return Ok(Some((value, into, pc + 2)));
                }
                self.put(into, value.0, value.1, pc)?;
                pc += 2;
            }
            tested = false;
            if tests.len() > MAX_DEPTH {
                return Ok(None);
            }
            let kept = tests.iter().find_map(|test| test.kept);
            let is_target = |pc: usize| tests.iter().any(|test| test.target == pc);
            if self.top() == floor + 1
                && matches!(
                    self.slots.get(floor),
                    Some(Slot::Value(..) | Slot::Table(..))
                )
            {
                let pair = self.skipped_pair(pc).filter(|(to, _)| *to == floor);
                let ready = match pair {
                    Some((_, pair)) => Some((Some(pair), pair + 2)),
                    None if kept == Some(floor) && is_target(pc) => Some((None, pc)),
                    None => None,
                };
                if let Some((pair, done)) = ready {
                    let ready = Ready {
                        start,
                        pair,
                        done,
                        into: floor,
                    };
                    let from = ready.first(tests);
                    start = tests.get(from).map_or(start, |test| test.start);
                    let last = self.take(floor)?;
                    let value = ready.value(tests.split_off(from), last)?;
                    if from == 0 {
                        return Ok(Some((value, floor, done)));
                    }
                    // Only a part of what is tested next.
                    self.put(floor, value.0, value.1, pc)?;
                    pc = done;
                    continue;
                }
            }
            // Step through what comes before the next test. The last value
            // has no test after it.
            if pc >= end || (self.declared_at(pc)).is_some_and(|count| count > self.base) {
                return Ok(None);
            }
            let ins = self.at(pc)?;
            // Straight into a variable?
            if ins.a < self.base && ins.op != Op::Call && fills(&ins, ins.a) {
                let into = ins.a;
                let pair = self.skipped_pair(pc + 1).filter(|(to, _)| *to == into);
                let (pair, done) = match pair {
                    Some((_, pair)) => (Some(pair), pair + 2),
                    None if kept == Some(into) && is_target(pc + 1) => (None, pc + 1),
                    None => return Ok(None),
                };
                let ready = Ready {
                    start,
                    pair,
                    done,
                    into,
                };
                if ready.first(tests) > 0 {
                    return Ok(None);
                }
                let last = self.value_of(pc)?;
                let value = ready.value(std::mem::take(tests), last)?;
                return Ok(Some((value, into, done)));
            }
            if is_test(ins.op) {
                match self.found(pc, start, floor, end)? {
                    Found::Test(test) => {
                        pc = test.next;
                        start = pc;
                        tested = true;
                        tests.push(test);
                    }
                    Found::Value(next) => pc = next,
                }
            } else if ins.op == Op::Jmp {
                return Ok(None);
            } else {
                pc = self.step(pc)?;
            }
        }
    }

    /// The test at `pc`, or the longer expression it is a part of.
    fn found(&mut self, pc: usize, start: usize, floor: usize, end: usize) -> Step<Found> {
        let ins = self.at(pc)?;
        // What the test itself uses up doesn't wait for it.
        let reads = [ins.b, ins.c];
        let reads = &reads[..if ins.op == Op::Test { 1 } else { 2 }];
        let used = (reads.iter())
            .filter(|reg| (floor..MAXSTACK).contains(*reg))
            .count();
        if self.top() <= floor + used {
            return self.test(pc, start).map(Found::Test);
        }
        match self.chain(pc, end)? {
            Chain::Value { value, into, next } => {
                self.put(into, value.0, value.1, pc)?;
                Ok(Found::Value(next))
            }
            Chain::Condition { .. } => Err(Stop::Statement),
        }
    }

    /// The register that the two instructions at `pc` put false or true in,
    /// depending on which one is jumped to.
    fn true_or_false(&self, pc: usize) -> Option<usize> {
        match self.code.ins.get(pc..pc + 2)? {
            [no, yes]
                if no.op == Op::LoadBool
                    && yes.op == Op::LoadBool
                    && (no.b, no.c, yes.b, yes.c) == (0, 1, 1, 0)
                    && no.a == yes.a =>
            {
                Some(no.a)
            }
            _ => None,
        }
    }

    /// The same when the jump at `pc` skips them, and where they are.
    fn skipped_pair(&self, pc: usize) -> Option<(usize, usize)> {
        let ins = self.code.ins.get(pc)?;
        let into = self.true_or_false(pc + 1)?;
        // Right after them, or on from there with a jump that follows.
        let over =
            ins.op == Op::Jmp && (jump(ins, pc) == pc + 3 || self.leads(pc + 3, jump(ins, pc)));
        over.then_some((into, pc + 1))
    }

    /// What the instruction at `pc` would put in a variable.
    fn value_of(&mut self, pc: usize) -> Step<Taken> {
        let trying = self.trying.take();
        let (before, since) = (self.out.len(), self.since);
        let result = self.step(pc);
        self.trying = trying;
        result?;
        match self.out.pop() {
            Some(Stat {
                kind: StatKind::Assign { mut values, .. },
                ..
            }) if self.out.len() == before => {
                self.since = since;
                Ok((values.pop().unwrap_or(Expr::Nil), 1))
            }
            stat => {
                self.out.extend(stat);
                Err(Stop::Broken("a value that isn't one"))
            }
        }
    }

    /// Read the test at `pc`, whose code starts at `start`.
    fn test(&mut self, pc: usize, start: usize) -> Step<Test> {
        let Ins { op, a, b, c, .. } = self.at(pc)?;
        let after = self.at(pc + 1)?;
        if after.op != Op::Jmp {
            return Err(Stop::Broken("a test without a jump"));
        }
        let (value, when, kept, own) = if op == Op::Test {
            // Kept where it is, it looks like a variable.
            let own = a == b
                && self.is_step(b)
                && b + 1 == self.top()
                && self.live.after(&self.code.ins, pc, b);
            if !own {
                self.sort_out(&[b], None, pc)?;
            }
            (self.take(b)?, c != 0, (own || a != b).then_some(a), own)
        } else {
            (self.comparison(op, b, c, pc)?, a != 0, None, false)
        };
        if value.1 > MAX_DEPTH {
            return Err(Stop::Broken("an expression nested too deep"));
        }
        Ok(Test {
            value: value.0,
            depth: value.1,
            when,
            target: jump(&after, pc + 1),
            start,
            next: pc + 2,
            kept,
            own,
        })
    }

    fn comparison(&mut self, op: Op, b: usize, c: usize, pc: usize) -> Step<Taken> {
        self.sort_out_operands(&[b.min(c), b.max(c)], None, pc)?;
        // `>` is `<` with the sides swapped, which shows in the order they
        // were worked out in.
        let constant = |x: usize| x >= MAXSTACK;
        let step = |x: usize| !constant(x) && self.is_step(x);
        let swapped = op != Op::Eq
            && match (step(b), step(c)) {
                (true, true) => b > c,
                // A number usually comes second, and so does a variable.
                _ if constant(b) != constant(c) => {
                    constant(b) == self.code.first.binary_search(&pc).is_err()
                }
                (left, right) => !left && right,
            };
        let (first, second) = if swapped { (c, b) } else { (b, c) };
        let (right, deep) = self.operand(second)?;
        let (left, depth) = self.operand(first)?;
        // `~=` and `not (a < b)` only jump the other way.
        let op = match (op, swapped) {
            (Op::Eq, _) => Binary::Equal,
            (Op::Lt, false) => Binary::Less,
            (Op::Lt, true) => Binary::Greater,
            (_, false) => Binary::LessEqual,
            (_, true) => Binary::GreaterEqual,
        };
        let value = Expr::Binary(op, Box::new((left, right)));
        Ok((value, depth.max(deep) + 1))
    }
}
