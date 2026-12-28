//! ESD decision pages. State entries, transitions and nested conditions stay
//! distinct, including the edge back to the current state when no test passes.
use crate::{DASH, Moves, number};
use std::collections::BTreeMap;
use veyveytool_esd::{Command, Esd, Op, State, decompile, operations};
use veyveytool_fight::chart::{Action, Block, Chart, Condition, Exit, Id, Page, Step};

mod condition;

/// One page per state group, in the same order as the script viewer.
pub fn chart(esd: &Esd, moves: &Moves) -> Chart {
    let mut chart = Chart::default();
    let attacks = attack_slots(esd);
    for (&group, states) in &esd.groups {
        let page = chart.pages.len();
        let mut reader = Reader {
            chart: &mut chart,
            moves,
            attacks: &attacks,
            page,
            blocks: BTreeMap::new(),
            entries: states.keys().enumerate().map(|(i, &s)| (s, i)).collect(),
            state: 0,
            rolls: BTreeMap::new(),
            registers: Default::default(),
        };
        for &id in states.keys() {
            reader.state = id;
            reader.push(Exit::Return);
        }
        for (&id, state) in states {
            reader.read(id, state);
        }
        let blocks = reader.blocks;
        chart.pages.push(Page {
            function: format!("StateGroup_{group}"),
            line: 0,
            entry: 0,
            blocks,
        });
        if !states.is_empty() && group < 1_000_000 {
            chart.neutral.get_or_insert(page);
        }
    }
    chart
}

#[derive(Clone, Copy, PartialEq)]
struct Slots {
    page: usize,
    slot: usize,
    dash: Option<usize>,
}

// A group can pass its argument through several other groups before the
// attack command. Keep only unambiguous parameter mappings.
fn attack_slots(esd: &Esd) -> BTreeMap<i64, Slots> {
    let mut result = BTreeMap::<i64, Slots>::new();
    loop {
        let before = result.len();
        for (page, (&group, states)) in esd.groups.iter().enumerate() {
            if result.contains_key(&group) {
                continue;
            }
            let mut candidates = states.values().flat_map(|s| &s.entry).filter_map(|cmd| {
                let arg = |i: usize| match operations(cmd.args.get(i)?).as_slice() {
                    [Op::Number(n), Op::Argument] => Some(*n as usize),
                    _ => None,
                };
                let (slot, dash) = match (cmd.bank, cmd.id) {
                    (1, 5204) => (0, Some(1)),
                    (5, 5204) => (1, Some(2)),
                    (6, callee) => {
                        let target = result.get(&i64::from(callee))?;
                        (target.slot, target.dash)
                    }
                    _ => return None,
                };
                Some(Slots {
                    page,
                    slot: arg(slot)?,
                    dash: dash.and_then(arg),
                })
            });
            if let Some(first) = candidates.next()
                && candidates.all(|v| v == first)
            {
                result.insert(group, first);
            }
        }
        if result.len() == before {
            return result;
        }
    }
}

struct Reader<'a> {
    chart: &'a mut Chart,
    moves: &'a Moves,
    attacks: &'a BTreeMap<i64, Slots>,
    page: usize,
    entries: BTreeMap<i64, usize>,
    blocks: BTreeMap<usize, Block>,
    state: i64,
    rolls: BTreeMap<String, (i64, i64)>,
    registers: condition::Registers,
}

impl Reader<'_> {
    fn push(&mut self, exit: Exit) -> usize {
        let block = self.blocks.len();
        let id = Id {
            page: self.page,
            block,
        };
        let start = usize::try_from(self.state).unwrap_or_default();
        self.blocks.insert(
            block,
            Block {
                id,
                start,
                end: start.saturating_add(1),
                steps: Vec::new(),
                exit,
            },
        );
        block
    }

    fn read(&mut self, id: i64, s: &State) {
        self.state = id;
        self.rolls.clear();
        self.registers = Default::default();
        let entry = self.entries[&id];
        let during = self.push(Exit::Return);
        let tests = self.push(Exit::Return);
        self.commands(entry, &s.entry, during);
        self.commands(during, &s.during, tests);
        self.ways(tests, &s.conditions, s, during);
    }

    fn connect(&mut self, at: usize, exit: Exit) {
        let b = self.blocks.get_mut(&at).expect("reserved ESD block");
        if let Exit::Branch { condition, .. } = &exit {
            if condition::phase(condition) {
                self.chart.phases.push(b.id);
            }
            if condition::opener(condition) {
                self.chart.openers.push(b.id);
            }
        }
        b.exit = exit;
    }

    fn branch(&mut self, at: usize, code: &[u8], yes: usize, no: usize) {
        let raw = decompile(code);
        // What another question kept isn't in the words of this one.
        let keeps = operations(code)
            .iter()
            .any(|op| matches!(op, Op::Store(_) | Op::Load(_)));
        let condition = condition::read(code, &self.rolls, &mut self.registers)
            .filter(|c| keeps || !matches!(c, Condition::Other(_)))
            .unwrap_or_else(|| Condition::Other(raw.clone()));
        self.connect(
            at,
            Exit::Branch {
                condition,
                yes,
                no,
                tests: vec![(at, raw)],
            },
        );
    }

    fn ways(
        &mut self,
        mut at: usize,
        ways: &[veyveytool_esd::Condition],
        s: &State,
        fallback: usize,
    ) {
        for way in ways {
            let saved = self.rolls.clone();
            let yes = self.push(Exit::Return);
            let no = self.push(Exit::Return);
            self.branch(at, &way.evaluator, yes, no);
            // The next question is only asked after this one, not after those
            // that a yes leads to.
            let registers = self.registers.clone();
            let mut action = yes;
            if way.target.is_some() && !s.exit.is_empty() {
                action = self.push(Exit::Return);
                self.commands(yes, &s.exit, action);
            }
            if let Some(target) = way.target {
                let next = self
                    .entries
                    .get(&target)
                    .copied()
                    .unwrap_or_else(|| self.push(Exit::Return));
                self.commands(action, &way.pass, next);
            } else if way.subconditions.is_empty() {
                self.commands(action, &way.pass, no);
            } else {
                let sub = self.push(Exit::Return);
                self.commands(action, &way.pass, sub);
                self.ways(sub, &way.subconditions, s, no);
            }
            self.rolls = saved;
            self.registers = registers;
            at = no;
        }
        self.connect(at, Exit::Goto(fallback));
    }

    fn commands(&mut self, mut at: usize, list: &[Command], next: usize) {
        for cmd in list {
            let mut args = cmd.args.as_slice();
            let mut after = None;
            if cmd.bank == 5
                && let Some((guard, rest)) = args.split_first()
            {
                let yes = self.push(Exit::Return);
                let no = self.push(Exit::Return);
                self.branch(at, guard, yes, no);
                at = yes;
                after = Some(no);
                args = rest;
            }
            let args: Vec<_> = args.iter().map(|e| decompile(e)).collect();
            let text = format!("{}:{}({})", cmd.bank, cmd.id, args.join(", "));
            let action = self.action(cmd, &args);
            self.blocks
                .get_mut(&at)
                .expect("command block")
                .steps
                .push(Step { text, action });
            if (cmd.bank, cmd.id) == (7, -1) {
                return;
            }
            if let Some(n) = after {
                self.connect(at, Exit::Goto(n));
                at = n;
            }
        }
        self.connect(at, Exit::Goto(next));
    }

    fn record(&mut self, raw: &str, dash: Option<&String>, page: usize) -> Option<u32> {
        let mut act = number(raw.parse().ok()?)?;
        if dash.is_some_and(|s| s == "1") && !self.moves.hits(act + DASH).is_empty() {
            act += DASH;
        }
        let entry = self.chart.acts.entry(act).or_default();
        entry.page.get_or_insert(page);
        entry.animations = self.moves.hits(act).to_vec();
        Some(act)
    }

    fn action(&mut self, cmd: &Command, args: &[String]) -> Action {
        match (cmd.bank, cmd.id, args) {
            (6, group, _) => {
                let animation = self.attacks.get(&i64::from(group)).copied().and_then(
                    |Slots { page, slot, dash }| {
                        let act =
                            self.record(args.get(slot)?, dash.and_then(|i| args.get(i)), page)?;
                        self.moves.hits(act).first().copied()
                    },
                );
                Action::Goal {
                    goal: format!("StateGroup_{group}"),
                    animation,
                    args: args.to_vec(),
                }
            }
            (1 | 5, 2, [slot]) => Action::SetTimer {
                key: slot.clone(),
                value: "0".into(),
            },
            (5, 1, [slot, ..]) => {
                self.rolls.remove(slot);
                Action::Other
            }
            (1, 1, [slot, lo, hi]) => {
                self.rolls.remove(slot);
                if let (Ok(l), Ok(h)) = (lo.parse(), hi.parse()) {
                    self.rolls.insert(slot.clone(), (l, h));
                }
                Action::Other
            }
            (1 | 5, 5300, [flag, value]) => Action::SetCounter {
                key: format!("f5900({flag})"),
                value: value.clone(),
            },
            (1 | 5, 5204, [raw, ..]) => self
                .record(raw, args.get(1), self.page)
                .map(Action::Act)
                .unwrap_or_else(|| Action::Goal {
                    goal: "5204".into(),
                    animation: None,
                    args: args.to_vec(),
                }),
            _ => Action::Other,
        }
    }
}
