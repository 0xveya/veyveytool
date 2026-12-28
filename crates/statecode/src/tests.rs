//! Runs a state machine and its code side by side. Both ask the same made-up
//! game, and have to do the same things at the same time.
use super::*;
use crate::expr::{COUNTER, ROLL, STATE_TIME, TIMER};
use std::collections::BTreeMap;
use veyveytool_esd::{Binary, Command, Condition, Op, State, operations};

const PART: i64 = 0x7FFF_FFFF;
/// So long a run is compared.
const EVENTS: usize = 60;
const TICKS: u64 = 400;

fn mix(values: &[u64]) -> u64 {
    let mut hash = 0x9E37_79B9_7F4A_7C15u64;
    for value in values {
        hash = (hash ^ value).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        hash ^= hash >> 29;
    }
    hash
}

/// What both look at and change.
#[derive(Default)]
struct Game {
    seed: u64,
    returns: machine::Returns,
    tick: u64,
    rolled: u64,
    ran: u64,
    /// Rolls, timers and counters.
    kept: BTreeMap<(u32, i64), f64>,
    done: Vec<String>,
    /// What the group that runs returns, and when.
    run: Option<(u64, f64)>,
    entered: u64,
}

impl Game {
    fn over(&self) -> bool {
        self.done.len() >= EVENTS || self.tick >= TICKS
    }

    fn ask(&self, id: u32, args: &[f64]) -> f64 {
        let slot = args.first().map_or(0, |slot| *slot as i64);
        let kept = self.kept.get(&(id, slot)).copied().unwrap_or(0.);
        match id {
            // A state is first asked after it did something for a tick.
            STATE_TIME => (self.tick - self.entered + 1) as f64,
            ROLL | COUNTER => kept,
            TIMER => self.tick as f64 - kept,
            id => {
                let args = args.iter().map(|arg| arg.to_bits());
                // Changes now and then, not all the time.
                let asked: Vec<u64> = [self.seed, id.into(), self.tick / 3]
                    .into_iter()
                    .chain(args)
                    .collect();
                let answer = mix(&asked);
                match id {
                    7001 | 5008 => (answer % 12) as f64,
                    _ => (answer % 2) as f64,
                }
            }
        }
    }

    fn act(&mut self, id: i32, args: &[f64]) {
        match (id, args) {
            (1, [slot, from, to]) => {
                self.rolled += 1;
                let roll = mix(&[self.seed, 1, self.rolled]) % 100;
                let roll = from + (to - from) * roll as f64 / 100.;
                self.kept.insert((ROLL, *slot as i64), roll);
            }
            (2, [slot]) => {
                self.kept.insert((TIMER, *slot as i64), self.tick as f64);
            }
            (5300, [slot, value]) => {
                self.kept.insert((COUNTER, *slot as i64), *value);
            }
            _ => {}
        }
        self.done.push(format!("{}: {id} {args:?}", self.tick));
    }

    fn start(&mut self, group: i64, args: &[f64]) {
        self.ran += 1;
        let how = mix(&[self.seed, 2, self.ran]);
        let over = self.tick + how % 5;
        let result = (how / 7 % 3) as usize;
        self.run = match self.returns.get(&group) {
            Some(Some(values)) if values.is_empty() => None,
            Some(Some(values)) => {
                let value = values.iter().nth(result % values.len()).unwrap();
                Some((over, *value as f64))
            }
            _ => Some((over, result as f64)),
        };
        self.done
            .push(format!("{}: run {group} {args:?}", self.tick));
    }

    /// `None` while the group still runs.
    fn result(&self) -> Option<f64> {
        let (over, result) = self.run?;
        (over <= self.tick).then_some(result)
    }
}

fn sum(op: Binary, a: f64, b: f64) -> f64 {
    let truth = |yes: bool| f64::from(yes);
    match op {
        Binary::Add => a + b,
        Binary::Subtract => a - b,
        Binary::Multiply => a * b,
        Binary::Divide => a / b,
        Binary::AtMost => truth(a <= b),
        Binary::AtLeast => truth(a >= b),
        Binary::Less => truth(a < b),
        Binary::Greater => truth(a > b),
        Binary::Equal => truth(a == b),
        Binary::NotEqual => truth(a != b),
        Binary::And => truth(a != 0. && b != 0.),
        Binary::Or => truth(a != 0. || b != 0.),
    }
}

/// Stands for a group that still runs. Equal to nothing else.
const ONGOING: f64 = -77.;

/// The machine as the game has it.
struct Machine<'a> {
    states: &'a BTreeMap<i64, State>,
    args: &'a [f64],
    registers: [f64; 8],
}

impl Machine<'_> {
    fn value(&mut self, game: &Game, code: &[u8]) -> f64 {
        let mut stack: Vec<f64> = Vec::new();
        for op in operations(code) {
            let value = match op {
                Op::Number(number) => number,
                Op::Call(count) => {
                    let args = stack.split_off(stack.len() - usize::from(count));
                    game.ask(stack.pop().unwrap() as u32, &args)
                }
                Op::Binary(op) => {
                    let (b, a) = (stack.pop().unwrap(), stack.pop().unwrap());
                    sum(op, a, b)
                }
                Op::Negate => -stack.pop().unwrap(),
                Op::Not => f64::from(stack.pop().unwrap() == 0.),
                Op::Store(at) => {
                    self.registers[usize::from(at)] = *stack.last().unwrap();
                    continue;
                }
                Op::Load(at) => self.registers[usize::from(at)],
                Op::Argument => self.args[stack.pop().unwrap() as usize],
                Op::CallResult => game.result().unwrap_or(ONGOING),
                Op::CallOngoing => ONGOING,
                Op::Other => 0.,
            };
            stack.push(value);
        }
        stack.pop().unwrap()
    }

    /// `Some` when it returns.
    fn commands(&mut self, game: &mut Game, commands: &[Command]) -> Option<f64> {
        for command in commands {
            let mut args: Vec<f64> = Vec::new();
            for arg in &command.args {
                args.push(self.value(game, arg));
            }
            match (command.bank, command.id) {
                (6, group) => game.start(group.into(), &args),
                (7, -1) => return Some(args[0]),
                (5, id) => {
                    if args.remove(0) != 0. {
                        game.act(id, &args);
                    }
                }
                (_, id) => game.act(id, &args),
            }
        }
        None
    }

    fn way<'c>(&mut self, game: &Game, ways: &'c [Condition]) -> Option<&'c Condition> {
        for way in ways {
            if self.value(game, &way.evaluator) == 0. {
                continue;
            }
            if way.target.is_some() || way.subconditions.is_empty() {
                return Some(way);
            }
            if let Some(way) = self.way(game, &way.subconditions) {
                return Some(way);
            }
        }
        None
    }

    fn run(&mut self, game: &mut Game) -> Option<f64> {
        let states = self.states;
        let mut at = *states.keys().next().unwrap();
        // States may go round without doing anything.
        for _ in 0..2000 {
            let state = &states[&at];
            game.entered = game.tick;
            game.run = None;
            if let Some(value) = self.commands(game, &state.entry) {
                return Some(value);
            }
            let way = loop {
                self.commands(game, &state.during);
                if game.over() {
                    return None;
                }
                if let Some(way) = self.way(game, &state.conditions) {
                    break way;
                }
                game.tick += 1;
            };
            if way.target.is_some() {
                self.commands(game, &state.exit);
            }
            if let Some(value) = self.commands(game, &way.pass) {
                return Some(value);
            }
            at = way.target?;
        }
        None
    }
}

/// How a part of the code ends.
enum End {
    Next,
    Break,
    Goto(i64),
    Return(Option<f64>),
    /// The comparison is over.
    Stop,
}

struct Reader<'a> {
    args: &'a [f64],
    steps: usize,
}

impl Reader<'_> {
    fn value(&self, game: &Game, expr: &Expr) -> f64 {
        let truth = |yes: bool| f64::from(yes);
        let value = |expr: &Expr| self.value(game, expr);
        match expr {
            Expr::Number(number) => *number,
            Expr::Query(id, args) => {
                let args: Vec<f64> = args.iter().map(value).collect();
                game.ask(*id, &args)
            }
            Expr::Argument(index) => self.args[value(index) as usize],
            Expr::Result => game.result().unwrap_or(ONGOING),
            Expr::Finished => truth(game.result().is_some()),
            Expr::Returned(part) => truth(game.result() == Some(value(part))),
            Expr::Negate(part) => -value(part),
            Expr::Not(part) => truth(value(part) == 0.),
            Expr::All(parts) => truth(parts.iter().all(|part| value(part) != 0.)),
            Expr::Any(parts) => truth(parts.iter().any(|part| value(part) != 0.)),
            Expr::Binary(op, sides) => sum(*op, value(&sides.0), value(&sides.1)),
            Expr::Text(_) | Expr::Kept(_) => panic!("{expr:?}"),
        }
    }

    fn holds(&self, game: &Game, expr: &Expr) -> bool {
        self.value(game, expr) != 0.
    }

    fn act(&self, game: &mut Game, action: &Action) {
        let value = |expr: &Expr| self.value(game, expr);
        let (id, args) = match action {
            Action::Roll { slot, from, to } => (1, vec![value(slot), value(from), value(to)]),
            Action::Timer(slot) => (2, vec![value(slot)]),
            Action::Counter { slot, value: to } => (5300, vec![value(slot), value(to)]),
            Action::Command { id, args } => (*id, args.iter().map(value).collect()),
            Action::When(when, action) => {
                if self.holds(game, when) {
                    self.act(game, action);
                }
                return;
            }
            Action::Run { .. } | Action::Return(_) => panic!("{action:?}"),
        };
        game.act(id, &args);
    }

    /// Does `during` until `when` says something.
    fn wait<T>(
        &self,
        game: &mut Game,
        during: &During,
        when: impl Fn(&Game) -> Option<T>,
    ) -> Option<T> {
        loop {
            during.iter().for_each(|action| self.act(game, action));
            if game.over() {
                return None;
            }
            if let Some(found) = when(game) {
                return Some(found);
            }
            game.tick += 1;
        }
    }

    /// Runs `block`, also when it jumps to a label in it.
    fn block(&mut self, game: &mut Game, block: &Block, mut jump: Option<i64>) -> End {
        'again: loop {
            for stat in block {
                if let Some(to) = jump {
                    if !leads_to(stat, to) {
                        continue;
                    }
                    if stat.kind == Kind::Label(to) {
                        jump = None;
                        continue;
                    }
                }
                match self.stat(game, stat, jump.take()) {
                    End::Next => {}
                    End::Goto(to) if block.iter().any(|stat| leads_to(stat, to)) => {
                        jump = Some(to);
                        continue 'again;
                    }
                    end => return end,
                }
            }
            return End::Next;
        }
    }

    fn stat(&mut self, game: &mut Game, stat: &Stat, jump: Option<i64>) -> End {
        self.steps += 1;
        if self.steps > 20_000 || game.over() {
            return End::Stop;
        }
        if stat.enters && jump.is_none() {
            game.entered = game.tick;
        }
        match &stat.kind {
            Kind::Do(action) => self.act(game, action),
            Kind::Call { group, args, .. } => {
                let args: Vec<f64> = args.iter().map(|arg| self.value(game, arg)).collect();
                game.start(*group, &args);
                if self.wait(game, &Vec::new(), Game::result).is_none() {
                    return End::Stop;
                }
            }
            Kind::Start { group, args } => {
                let args: Vec<f64> = args.iter().map(|arg| self.value(game, arg)).collect();
                game.start(*group, &args);
            }
            Kind::If {
                waits,
                arms,
                otherwise,
            } => {
                if let Some(to) = jump {
                    let bodies = arms.iter().map(|arm| &arm.body).chain([otherwise]);
                    let mut bodies = bodies.filter(|body| body.iter().any(|s| leads_to(s, to)));
                    return self.block(game, bodies.next().unwrap(), jump);
                }
                let holds = |game: &Game| arms.iter().find(|arm| self.holds(game, &arm.when));
                let body = match waits {
                    None => holds(game).map_or(otherwise, |arm| &arm.body),
                    Some(during) => match self.wait(game, during, holds) {
                        Some(arm) => &arm.body,
                        None => return End::Stop,
                    },
                };
                return self.block(game, body, None);
            }
            Kind::Until { during, when } => {
                let holds = |game: &Game| self.holds(game, when).then_some(());
                if self.wait(game, during, holds).is_none() {
                    return End::Stop;
                }
            }
            Kind::Forever(during) => {
                self.wait(game, during, |_| None::<()>);
                return End::Stop;
            }
            Kind::While { when, body } => {
                let mut jump = jump;
                while jump.is_some() || self.holds(game, when) {
                    match self.block(game, body, jump.take()) {
                        End::Next => {}
                        End::Break => break,
                        end => return end,
                    }
                    self.steps += 1;
                }
            }
            Kind::Repeat { body, until } => {
                let mut jump = jump;
                loop {
                    match self.block(game, body, jump.take()) {
                        End::Next if self.holds(game, until) => break,
                        End::Next => {}
                        End::Break => break,
                        end => return end,
                    }
                }
            }
            Kind::Break => return End::Break,
            Kind::Goto(to) => return End::Goto(*to),
            Kind::Label(_) => {}
            Kind::Return(value) => {
                return End::Return(value.as_ref().map(|value| self.value(game, value)));
            }
        }
        End::Next
    }
}

/// Whether the label is somewhere in it.
fn leads_to(stat: &Stat, label: i64) -> bool {
    let mut found = false;
    tidy::each(std::slice::from_ref(stat), &mut |stat| {
        found |= stat.kind == Kind::Label(label);
    });
    found
}

/// Runs every group of `esd` for some games in both ways.
fn compare(esd: &Esd, seeds: std::ops::Range<u64>) {
    let code = Code::new(esd);
    let args: Vec<f64> = (0..32).map(|index| f64::from(index % 9)).collect();
    for function in &code.functions {
        let states = &esd.groups[&function.group];
        for seed in seeds.clone() {
            let game = || Game {
                seed,
                returns: machine::returns(esd),
                ..Game::default()
            };
            let (mut machine, mut read) = (game(), game());
            let registers = [0.; 8];
            let args = &args;
            let returned = Machine {
                states,
                args,
                registers,
            }
            .run(&mut machine);
            let mut reader = Reader { args, steps: 0 };
            let end = reader.block(&mut read, &function.body, None);
            let shown = || {
                let index = code.functions.iter().position(|f| f == function);
                code.text(index.unwrap()).text
            };
            let count = machine.done.len().min(read.done.len());
            let (a, b) = (&machine.done[..count], &read.done[..count]);
            assert_eq!(a, b, "seed {seed}\n{}", shown());
            if machine.over() || machine.done.len() >= EVENTS || reader.steps > 20_000 {
                continue;
            }
            assert_eq!(machine.done, read.done, "seed {seed}\n{}", shown());
            match (returned, end) {
                (Some(value), End::Return(Some(read))) => {
                    assert_eq!(value, read, "seed {seed}\n{}", shown());
                }
                (Some(_), End::Return(None) | End::Next) => {}
                (None, End::Stop | End::Next) => {}
                (returned, _) => panic!("{returned:?}, seed {seed}\n{}", shown()),
            }
        }
    }
}

fn number(value: i32) -> Vec<u8> {
    match i8::try_from(value) {
        Ok(value @ -64..=63) => vec![(value + 64) as u8],
        _ => [&[0x82][..], &value.to_le_bytes()].concat(),
    }
}

fn ask(id: i32, args: &[i32]) -> Vec<u8> {
    let mut code = number(id);
    for arg in args {
        code.extend(number(*arg));
    }
    code.push(0x84 + args.len() as u8);
    code
}

fn is(question: Vec<u8>, how: u8, value: i32) -> Vec<u8> {
    [question, number(value), vec![how]].concat()
}

fn both(a: Vec<u8>, b: Vec<u8>) -> Vec<u8> {
    [a, b, vec![0x98]].concat()
}

const AT_LEAST: u8 = 0x94;
const LESS: u8 = 0x91;
const EQUAL: u8 = 0x95;
const NOT_EQUAL: u8 = 0x96;

/// The group that was run is over.
fn over() -> Vec<u8> {
    vec![0xB9, 0xBA, NOT_EQUAL]
}

fn result(value: i32) -> Vec<u8> {
    is(vec![0xB9], EQUAL, value)
}

fn command(bank: i32, id: i32, args: &[i32]) -> Command {
    let args = args.iter().map(|arg| number(*arg)).collect();
    Command { bank, id, args }
}

fn way(when: Vec<u8>, to: i64) -> Condition {
    Condition {
        target: Some(to),
        pass: Vec::new(),
        subconditions: Vec::new(),
        evaluator: when,
    }
}

fn leave(when: Vec<u8>, value: i32) -> Condition {
    Condition {
        target: None,
        pass: vec![command(7, -1, &[value])],
        ..way(when, 0)
    }
}

fn state(entry: Vec<Command>, conditions: Vec<Condition>) -> State {
    State {
        id: 0,
        conditions,
        entry,
        exit: Vec::new(),
        during: Vec::new(),
    }
}

fn group(states: Vec<State>) -> BTreeMap<i64, State> {
    (0..).zip(states).collect()
}

fn text(states: Vec<State>) -> String {
    let esd = Esd {
        name: None,
        groups: BTreeMap::from([(PART - 29, group(states))]),
    };
    compare(&esd, 0..200);
    let text = Code::new(&esd).text(0).text;
    text.trim_end().to_owned()
}

fn always() -> Vec<u8> {
    number(1)
}

#[test]
fn a_state_reached_from_one_place_stands_there() {
    let near = is(is(ask(7001, &[]), AT_LEAST, 5), NOT_EQUAL, 1);
    let target = is(ask(5050, &[7]), NOT_EQUAL, 0);
    let small = is(is(ask(1, &[0]), LESS, 40), NOT_EQUAL, 0);
    let shown = text(vec![
        // Nothing but a way on.
        state(vec![], vec![way(always(), 1)]),
        state(
            vec![command(1, 1, &[0, 1, 100])],
            vec![way(both(target, near), 2), way(small, 3), way(always(), 4)],
        ),
        state(
            vec![command(6, (PART - 18) as i32, &[180, 4])],
            vec![way(over(), 5)],
        ),
        state(vec![command(1, 5204, &[12, 0])], vec![way(always(), 5)]),
        state(vec![command(5, 5421, &[1])], vec![way(always(), 5)]),
        state(vec![], vec![leave(always(), 0)]),
    ]);
    assert_eq!(
        shown,
        "\
function x29()
    roll0 = Random(1, 100)
    if TargetStatus(7) and DistanceToTarget() < 5 then
        x18(180, 4)
    elseif roll0 < 40 then
        Attack(12, 0)
    else
        StopMoving()
    end
end"
    );
}

#[test]
fn what_makes_no_difference_is_not_asked() {
    let run = command(6, (PART - 18) as i32, &[]);
    let shown = text(vec![
        state(vec![run], vec![way(result(2), 1), way(over(), 2)]),
        state(vec![], vec![leave(always(), 0)]),
        state(vec![], vec![leave(always(), 0)]),
    ]);
    assert_eq!(shown, "function x29()\n    x18()\nend");
}

#[test]
fn states_that_go_back_are_a_loop() {
    let run = |to| state(vec![command(6, (PART - 3) as i32, &[1])], to);
    let shown = text(vec![
        run(vec![way(result(1), 1), way(over(), 0)]),
        state(vec![command(1, 2, &[3])], vec![way(always(), 2)]),
        State {
            during: vec![command(1, 5505, &[])],
            ..state(
                vec![],
                vec![
                    leave(is(ask(2, &[3]), AT_LEAST, 8), 0),
                    way(is(ask(5001, &[]), NOT_EQUAL, 1), 0),
                ],
            )
        },
    ]);
    assert_eq!(
        shown,
        "\
function x29()
    while true do
        local result = x3(1)
        if result == 1 then
            timer3 = 0
            repeat
                WalkFacingTarget()
            until timer3 >= 8 or not Attacking()
            if timer3 >= 8 then
                return
            end
        end
    end
end"
    );
}

#[test]
fn a_condition_at_the_start_or_the_end_belongs_to_the_loop() {
    let hits = || is(ask(5008, &[]), AT_LEAST, 6);
    let attack = |to| state(vec![command(1, 5204, &[10, 0])], to);
    let after = state(vec![command(1, 5421, &[])], vec![leave(always(), 0)]);
    let shown = text(vec![
        state(vec![], vec![way(hits(), 2), way(always(), 1)]),
        attack(vec![way(is(ask(5001, &[]), EQUAL, 0), 0)]),
        after.clone(),
    ]);
    assert_eq!(
        shown,
        "\
function x29()
    while HitsOfCombo() < 6 do
        Attack(10, 0)
        WaitUntil(not Attacking())
    end
    StopMoving()
end"
    );
    let shown = text(vec![attack(vec![way(hits(), 1), way(always(), 0)]), after]);
    assert_eq!(
        shown,
        "\
function x29()
    repeat
        Attack(10, 0)
    until HitsOfCombo() >= 6
    StopMoving()
end"
    );
}

#[test]
fn a_group_that_is_only_started_leaves_time_for_questions() {
    let shown = text(vec![
        state(
            vec![command(6, (PART - 19) as i32, &[])],
            vec![way(over(), 1), way(is(ask(5015, &[]), NOT_EQUAL, 0), 2)],
        ),
        state(vec![command(1, 5300, &[1, 45])], vec![leave(always(), 0)]),
        state(
            vec![command(6, (PART - 13) as i32, &[60, 20])],
            vec![way(over(), 1)],
        ),
    ]);
    assert_eq!(
        shown,
        "\
function x29()
    Start(x19)
    WaitUntil(Finished() or HasToChase())
    if not Finished() then
        x13(60, 20)
    end
    counter1 = 45
end"
    );
}

/// A made-up machine with everything the game's have.
fn machine(seed: u64) -> Esd {
    let mut count = 0;
    let mut pick = |most: u64| {
        count += 1;
        mix(&[seed, 9, count]) % most
    };
    let mut groups = BTreeMap::new();
    for part in 0..3 {
        let size = 2 + pick(9) as i64;
        let mut states = BTreeMap::new();
        for id in 0..size {
            let act = |pick: &mut dyn FnMut(u64) -> u64| match pick(5) {
                0 => command(1, 1, &[pick(2) as i32, 0, 10]),
                1 => command(1, 2, &[pick(2) as i32]),
                2 => command(1, 5300, &[pick(2) as i32, pick(3) as i32]),
                3 => {
                    let mut command = command(5, 5206, &[0, 1, 0]);
                    command.args[0] = is(ask(5001, &[]), NOT_EQUAL, pick(2) as i32);
                    command
                }
                _ => command(1, 5204, &[pick(20) as i32, 0]),
            };
            let mut entry: Vec<Command> = (0..pick(3)).map(|_| act(&mut pick)).collect();
            let runs = pick(3) == 0;
            if runs {
                entry.push(command(6, (PART - (part + 1) % 4) as i32, &[1, 2]));
            }
            let during: Vec<Command> = match pick(5) {
                0 => vec![command(1, 5505, &[])],
                _ => vec![],
            };
            let exit: Vec<Command> = match pick(6) {
                0 => vec![command(1, 5421, &[])],
                _ => vec![],
            };
            let mut conditions = Vec::new();
            for index in 0..pick(5) {
                let mut when = match pick(8) {
                    0 => is(ask(1, &[pick(2) as i32]), LESS, 5),
                    1 => is(ask(2, &[pick(2) as i32]), AT_LEAST, 4),
                    2 => is(ask(3, &[]), AT_LEAST, pick(4) as i32),
                    3 => is(ask(5900, &[pick(2) as i32]), EQUAL, pick(3) as i32),
                    4 => is(is(ask(7001, &[]), AT_LEAST, 6), NOT_EQUAL, pick(2) as i32),
                    // Kept by one question for the next.
                    5 if index == 0 => is([ask(5008, &[]), vec![0xA7]].concat(), EQUAL, 2),
                    5 => is(ask(5008, &[]), LESS, 5),
                    6 => number(1),
                    _ => is(ask(5050, &[pick(3) as i32]), NOT_EQUAL, pick(2) as i32),
                };
                if runs && pick(3) > 0 {
                    let over = match pick(3) {
                        0 => over(),
                        value => result(value as i32),
                    };
                    when = match pick(2) {
                        0 => over,
                        _ => both(over, when),
                    };
                }
                let to = pick(size as u64 + 1) as i64;
                conditions.push(match to == size {
                    true => leave(when, pick(3) as i32),
                    false if pick(4) == 0 => Condition {
                        target: None,
                        pass: Vec::new(),
                        subconditions: vec![way(is(ask(5000, &[]), EQUAL, 1), to)],
                        evaluator: when,
                    },
                    false => way(when, to),
                });
            }
            let state = State {
                id,
                conditions,
                entry,
                exit,
                during,
            };
            states.insert(id, state);
        }
        groups.insert(PART - part, states);
    }
    Esd { name: None, groups }
}

#[test]
fn the_code_does_what_the_machine_does() {
    for seed in 0..1500 {
        compare(&machine(seed), 0..4);
    }
}
