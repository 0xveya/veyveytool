//! A script's state groups with their conditions and commands decoded once.
use std::collections::BTreeMap;
use veyveytool_esd::{Command, Condition, Esd, Op, State, operations};

pub(crate) type Code = Vec<Op>;

#[derive(Debug)]
pub(crate) struct Order {
    /// Its own number in the program.
    pub id: usize,
    /// Bank 5 commands only run when this holds.
    pub when: Option<Code>,
    pub what: What,
    pub args: Vec<Code>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What {
    /// Run another state group and wait for what it returns.
    Run(i64),
    Return,
    Plain(i32),
}

#[derive(Debug)]
pub(crate) struct Way {
    pub when: Code,
    pub target: Option<i64>,
    /// What it does on the way.
    pub pass: Vec<Order>,
    pub ways: Vec<Way>,
}

impl Way {
    /// Whether it ends the group.
    pub fn returns(&self) -> bool {
        self.pass.iter().any(|order| order.what == What::Return)
    }
}

#[derive(Debug)]
pub(crate) struct Place {
    pub ways: Vec<Way>,
    pub entry: Vec<Order>,
    /// What it does while it stays.
    pub during: Vec<Order>,
    pub exit: Vec<Order>,
}

#[derive(Debug)]
pub(crate) struct Program {
    pub groups: BTreeMap<i64, BTreeMap<i64, Place>>,
}

/// Groups from here on are parts of others; the ones below are the modes a
/// boss can be in.
const PARTS: i64 = 1_000_000;

/// The command to attack.
pub(crate) const ATTACK: i32 = 5204;

impl Program {
    pub fn new(esd: &Esd) -> Self {
        let mut read = Reader::default();
        let mut groups = BTreeMap::new();
        for (id, group) in &esd.groups {
            let states = group.iter().map(|(id, state)| (*id, read.place(state)));
            groups.insert(*id, states.collect());
        }
        Self { groups }
    }

    pub fn modes(&self) -> impl Iterator<Item = i64> {
        self.groups.keys().copied().filter(|id| *id < PARTS)
    }

    /// Whether any part of it attacks.
    pub fn attacks(&self) -> bool {
        fn attack(orders: &[Order]) -> bool {
            orders.iter().any(|order| order.what == What::Plain(ATTACK))
        }
        fn passes(way: &Way) -> bool {
            attack(&way.pass) || way.ways.iter().any(passes)
        }
        let mut places = self.groups.values().flat_map(BTreeMap::values);
        places.any(|place| {
            attack(&place.entry)
                || attack(&place.during)
                || attack(&place.exit)
                || place.ways.iter().any(passes)
        })
    }

    pub fn place(&self, group: i64, state: i64) -> Option<&Place> {
        self.groups.get(&group)?.get(&state)
    }
}

/// Numbers the commands as it reads them.
#[derive(Default)]
struct Reader {
    orders: usize,
}

impl Reader {
    fn place(&mut self, state: &State) -> Place {
        Place {
            ways: self.ways(&state.conditions),
            entry: self.orders(&state.entry),
            during: self.orders(&state.during),
            exit: self.orders(&state.exit),
        }
    }

    fn orders(&mut self, commands: &[Command]) -> Vec<Order> {
        let order = |command: &Command| {
            let mut args = command.args.iter().map(|arg| operations(arg));
            let when = (command.bank == 5).then(|| args.next()).flatten();
            let what = match (command.bank, command.id) {
                (6, group) => What::Run(i64::from(group)),
                (7, -1) => What::Return,
                (_, id) => What::Plain(id),
            };
            self.orders += 1;
            Order {
                id: self.orders,
                when,
                what,
                args: args.collect(),
            }
        };
        commands.iter().map(order).collect()
    }

    fn ways(&mut self, conditions: &[Condition]) -> Vec<Way> {
        let way = |condition: &Condition| Way {
            when: operations(&condition.evaluator),
            target: condition.target,
            pass: self.orders(&condition.pass),
            ways: self.ways(&condition.subconditions),
        };
        conditions.iter().map(way).collect()
    }
}
