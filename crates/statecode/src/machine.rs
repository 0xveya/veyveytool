//! A state group as what each state does and where it goes on, before it is
//! put in the order of code.
use crate::expr::{COUNTER, Expr, ROLL, Registers, TIMER, all, any};
use std::collections::{BTreeMap, BTreeSet};
use veyveytool_esd::{Binary, Command, Condition, Esd, State};

/// What a command does.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Rolls the dice for a number that is kept.
    Roll {
        slot: Expr,
        from: Expr,
        to: Expr,
    },
    /// Starts a clock.
    Timer(Expr),
    Counter {
        slot: Expr,
        value: Expr,
    },
    Command {
        id: i32,
        args: Vec<Expr>,
    },
    /// Only when it holds, checked once.
    When(Expr, Box<Action>),
    /// Runs another group.
    Run {
        group: i64,
        args: Vec<Expr>,
    },
    Return(Expr),
}

/// The attack command.
pub(crate) const ATTACK: i32 = 5204;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum To {
    State(i64),
    Return(Expr),
    /// It never goes on.
    Nowhere,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Way {
    pub when: Expr,
    /// What it does before it goes on.
    pub then: Vec<Action>,
    pub to: To,
}

/// How a state runs another group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Run {
    /// It does nothing before that is over.
    Waits,
    /// It looks at other things meanwhile.
    Starts,
}

#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub entry: Vec<Action>,
    pub run: Option<(Run, i64, Vec<Expr>)>,
    /// What it does again and again until it goes on.
    pub during: Vec<Action>,
    /// The first one that holds is taken.
    pub ways: Vec<Way>,
    /// Whether it waits until one of the ways holds. Else the last one is
    /// taken when no other is.
    pub waits: bool,
}

impl Node {
    /// Where it goes on right away without having done anything.
    fn passes(&self) -> Option<&Way> {
        let idle = self.entry.is_empty() && self.run.is_none() && self.during.is_empty();
        match self.ways.as_slice() {
            [way] if idle && !self.waits => Some(way),
            _ => None,
        }
    }
}

pub(crate) struct Group {
    pub entry: i64,
    pub nodes: BTreeMap<i64, Node>,
}

fn action(command: &Command, registers: &mut Registers) -> Action {
    let read = |code: &Vec<u8>, registers: &mut Registers| Expr::read(code, registers);
    let mut args: Vec<Expr> = (command.args.iter())
        .map(|arg| read(arg, registers))
        .collect();
    // Bank 5 has a condition in front of the arguments.
    let when = (command.bank == 5 && !args.is_empty()).then(|| args.remove(0).truth());
    let does = match (command.bank, command.id, <[Expr; 3]>::try_from(args)) {
        (6, group, args) => Action::Run {
            group: group.into(),
            args: args.map_or_else(|args| args, Vec::from),
        },
        (7, -1, args) => {
            let args = args.map_or_else(|args| args, Vec::from);
            Action::Return(args.into_iter().next().unwrap_or(Expr::Number(0.)))
        }
        (1 | 5, 1, Ok([slot, from, to])) => Action::Roll { slot, from, to },
        (_, id, args) => {
            let mut args = args.map_or_else(|args| args, Vec::from);
            match (id, args.len()) {
                (2, 1) => Action::Timer(args.remove(0)),
                (5300, 2) => Action::Counter {
                    value: args.remove(1),
                    slot: args.remove(0),
                },
                _ => Action::Command { id, args },
            }
        }
    };
    match when {
        Some(when) if !when.is_always() => Action::When(when, does.into()),
        _ => does,
    }
}

fn actions(commands: &[Command], registers: &mut Registers) -> Vec<Action> {
    let actions = commands.iter().map(|command| action(command, registers));
    let never = |action: &Action| matches!(action, Action::When(when, _) if when.is_never());
    actions.filter(|action| !never(action)).collect()
}

/// Every condition with a target, in the order they are asked.
fn flatten(
    conditions: &[Condition],
    above: &Expr,
    exit: &[Action],
    registers: &mut Registers,
    out: &mut Vec<Way>,
) {
    for condition in conditions {
        let own = match condition.evaluator.is_empty() {
            true => Expr::Number(1.),
            false => Expr::read(&condition.evaluator, registers).truth(),
        };
        let when = all([above.clone(), own]);
        let pass = actions(&condition.pass, registers);
        if condition.target.is_none() && !condition.subconditions.is_empty() {
            flatten(&condition.subconditions, &when, exit, registers, out);
            continue;
        }
        let mut then: Vec<Action> = Vec::new();
        let mut returns = None;
        for action in pass {
            match action {
                Action::Return(value) => {
                    returns = Some(value);
                    break;
                }
                action => then.push(action),
            }
        }
        let to = match (condition.target, returns) {
            (_, Some(value)) => To::Return(value),
            (Some(state), None) => To::State(state),
            // It only does something and asks on.
            (None, None) => continue,
        };
        // A group that returns is left without its state's exit.
        if matches!(to, To::State(_)) {
            then.splice(0..0, exit.iter().cloned());
        }
        out.push(Way { when, then, to });
    }
}

/// What each group can return, `None` for one that may return anything.
pub(crate) type Returns = BTreeMap<i64, Option<BTreeSet<i64>>>;

pub(crate) fn returns(esd: &Esd) -> Returns {
    fn look(conditions: &[Condition], add: &mut impl FnMut(&Command)) {
        for condition in conditions {
            condition.pass.iter().for_each(&mut *add);
            look(&condition.subconditions, add);
        }
    }
    let group = |(id, states): (&i64, &BTreeMap<i64, State>)| {
        let mut values = Some(BTreeSet::new());
        let mut add = |command: &Command| {
            if (command.bank, command.id) != (7, -1) {
                return;
            }
            let value = command.args.first().map_or(Some(0.), |code| {
                Expr::read(code, &mut Registers::default()).number()
            });
            match (value, &mut values) {
                (Some(value), Some(values)) => {
                    values.insert(value as i64);
                }
                _ => values = None,
            }
        };
        for state in states.values() {
            let lists = [&state.entry, &state.during, &state.exit];
            lists.into_iter().flatten().for_each(&mut add);
            look(&state.conditions, &mut add);
        }
        (*id, values)
    };
    esd.groups.iter().map(group).collect()
}

/// Whether it only holds once the group that was run is over.
fn needs_the_end(when: &Expr) -> bool {
    match when {
        Expr::Finished => true,
        Expr::Binary(Binary::Equal, sides) => {
            matches!(&**sides, (Expr::Result, Expr::Number(_)))
        }
        Expr::All(parts) => parts.iter().any(needs_the_end),
        Expr::Any(parts) => parts.iter().all(needs_the_end),
        _ => false,
    }
}

/// The condition without results that the group can't have, or always has.
fn with_results(when: Expr, values: &BTreeSet<i64>) -> Expr {
    let map = |parts: Vec<Expr>| {
        let parts = parts.into_iter();
        parts.map(|part| with_results(part, values))
    };
    match wanted(&when) {
        Some(value) if !values.contains(&value) => Expr::Number(0.),
        Some(_) if values.len() == 1 => Expr::Finished,
        Some(_) => when,
        None => match when {
            Expr::All(parts) => all(map(parts)),
            Expr::Any(parts) => any(map(parts)),
            when => when,
        },
    }
}

/// The condition for a group that runs beside it.
fn beside(when: Expr) -> Expr {
    let map = |parts: Vec<Expr>| parts.into_iter().map(beside).collect();
    match when {
        Expr::Binary(Binary::Equal, sides) if sides.0 == Expr::Result => {
            Expr::Returned(sides.1.into())
        }
        Expr::Binary(Binary::NotEqual, sides) if sides.0 == Expr::Result => {
            Expr::Not(Expr::Returned(sides.1.into()).into())
        }
        Expr::Not(part) => Expr::Not(beside(*part).into()),
        Expr::All(parts) => Expr::All(map(parts)),
        Expr::Any(parts) => Expr::Any(map(parts)),
        when => when,
    }
}

/// The condition once the group is over.
fn at_the_end(when: Expr) -> Expr {
    match when {
        Expr::Finished => Expr::Number(1.),
        Expr::Not(part) if *part == Expr::Finished => Expr::Number(0.),
        Expr::All(parts) => all(parts.into_iter().map(at_the_end)),
        Expr::Any(parts) => any(parts.into_iter().map(at_the_end)),
        when => when,
    }
}

/// Which number the result has to be, if nothing else is asked.
fn wanted(when: &Expr) -> Option<i64> {
    match when {
        Expr::Binary(Binary::Equal, sides) => match &**sides {
            (Expr::Result, Expr::Number(value)) => Some(*value as i64),
            _ => None,
        },
        _ => None,
    }
}

fn node(state: &State, returns: &Returns) -> Node {
    let mut registers = Registers::default();
    let mut entry = actions(&state.entry, &mut registers);
    let mut during = actions(&state.during, &mut registers);
    let exit = actions(&state.exit, &mut Registers::default());
    let mut ways = Vec::new();
    let always = Expr::Number(1.);
    flatten(&state.conditions, &always, &exit, &mut registers, &mut ways);

    // Nothing comes after a return.
    if let Some(at) = (entry.iter()).position(|action| matches!(action, Action::Return(_))) {
        let Some(Action::Return(value)) = entry.drain(at..).next() else {
            unreachable!("found there");
        };
        ways = vec![Way {
            when: Expr::Number(1.),
            then: Vec::new(),
            to: To::Return(value),
        }];
        during.clear();
    }
    let mut run = None;
    if let Some(at) = (entry.iter()).position(|action| matches!(action, Action::Run { .. })) {
        let Some(Action::Run { group, args }) = entry.drain(at..).next() else {
            unreachable!("found there");
        };
        if let Some(Some(values)) = returns.get(&group) {
            for way in &mut ways {
                let when = std::mem::replace(&mut way.when, Expr::Number(0.));
                way.when = with_results(when, values);
            }
        }
        let waits = during.is_empty() && ways.iter().all(|way| needs_the_end(&way.when));
        if !waits {
            for way in &mut ways {
                way.when = beside(std::mem::replace(&mut way.when, Expr::Number(0.)));
            }
        }
        run = Some((if waits { Run::Waits } else { Run::Starts }, group, args));
    }
    let mut waits = true;
    if let Some((Run::Waits, group, _)) = &run {
        for way in &mut ways {
            way.when = at_the_end(std::mem::replace(&mut way.when, Expr::Number(0.)));
        }
        // Every result it can have is looked at: the last one is the rest.
        if let Some(Some(values)) = returns.get(group) {
            let asked: Option<BTreeSet<i64>> = ways.iter().map(|way| wanted(&way.when)).collect();
            waits = asked.is_none_or(|asked| !values.is_subset(&asked)) || ways.is_empty();
        }
    }

    ways.retain(|way| !way.when.is_never());
    if let Some(at) = ways.iter().position(|way| way.when.is_always()) {
        ways.truncate(at + 1);
        waits = false;
    }
    // Yes or no: one of them holds.
    let answered = |at: usize| {
        let no = ways[at].when.clone().opposite();
        ways[..at].iter().any(|way| way.when == no)
    };
    if let Some(at) = (0..ways.len()).find(|at| answered(*at)) {
        ways.truncate(at + 1);
        waits = false;
    }
    join_alike(&mut ways);
    if !waits && let Some(last) = ways.last_mut() {
        last.when = Expr::Number(1.);
    }
    Node {
        entry,
        run,
        during,
        ways,
        waits,
    }
}

/// Ways next to each other that lead to the same become one.
fn join_alike(ways: &mut Vec<Way>) {
    ways.dedup_by(|next, way| {
        let same = way.to == next.to && way.then == next.then;
        if same {
            let whens = [&mut way.when, &mut next.when];
            let whens = whens.map(|when| std::mem::replace(when, Expr::Number(0.)));
            way.when = any(whens);
        }
        same
    });
}

impl Group {
    pub fn read(states: &BTreeMap<i64, State>, returns: &Returns) -> Option<Self> {
        let first = *states.keys().next()?;
        let mut nodes: BTreeMap<i64, Node> = (states.iter())
            .map(|(id, state)| (*id, node(state, returns)))
            .collect();
        // Where a state that does nothing goes on is where its ways lead.
        let mut aliases: BTreeMap<i64, Way> = BTreeMap::new();
        for id in states.keys() {
            let mut at = *id;
            let mut then = Vec::new();
            let mut seen = BTreeSet::new();
            let mut end = None;
            while let Some(way) = nodes.get(&at).and_then(Node::passes) {
                if !seen.insert(at) {
                    end = Some(To::Nowhere);
                    break;
                }
                then.extend(way.then.iter().cloned());
                end = Some(way.to.clone());
                match way.to {
                    To::State(next) => at = next,
                    _ => break,
                }
            }
            if let Some(to) = end {
                let when = Expr::Number(1.);
                aliases.insert(*id, Way { when, then, to });
            }
        }
        for node in nodes.values_mut() {
            for way in &mut node.ways {
                if let To::State(to) = way.to
                    && let Some(alias) = aliases.get(&to)
                {
                    way.then.extend(alias.then.iter().cloned());
                    way.to = alias.to.clone();
                }
                if let To::State(to) = way.to
                    && !states.contains_key(&to)
                {
                    way.to = To::Nowhere;
                }
            }
            join_alike(&mut node.ways);
            // Several ways may have become one that is always taken.
            if !node.waits
                && let Some(last) = node.ways.last_mut()
            {
                last.when = Expr::Number(1.);
            }
        }
        let mut entry = first;
        if let Some(way) = aliases.get(&first) {
            match &way.to {
                To::State(to) if way.then.is_empty() && states.contains_key(to) => entry = *to,
                _ => {}
            }
        }
        let aliased = |id: &i64| *id != entry && aliases.contains_key(id);
        nodes.retain(|id, _| !aliased(id));
        Some(Self { entry, nodes })
    }
}

/// The number of something that is remembered under one.
pub(crate) fn slot(kind: u32, index: &Expr) -> Option<String> {
    let kind = match kind {
        ROLL => "roll",
        TIMER => "timer",
        COUNTER => "counter",
        _ => return None,
    };
    let index = index.number().filter(|index| *index >= 0.)?;
    (index.fract() == 0.).then(|| format!("{kind}{index}"))
}

impl Action {
    /// Every value it is given.
    pub(crate) fn visit(&self, look: &mut impl FnMut(&Expr)) {
        match self {
            Self::Roll { slot, from, to } => [slot, from, to].into_iter().for_each(look),
            Self::Timer(slot) => look(slot),
            Self::Counter { slot, value } => [slot, value].into_iter().for_each(look),
            Self::Command { args, .. } | Self::Run { args, .. } => args.iter().for_each(look),
            Self::When(when, action) => {
                look(when);
                action.visit(look);
            }
            Self::Return(value) => look(value),
        }
    }
}
