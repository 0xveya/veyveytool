//! The state machines of Dark Souls II's AI as code that reads like the Lua of
//! the other games.
//!
//! A group of states becomes a function. A state waits until one of its
//! conditions holds and goes on in another state; here that is the order of
//! the code itself, with `if`, `while` and `return`. Only states that several
//! others lead to and that fit nowhere behind them keep a label to jump to.
//!
//! Functions and commands have the names that [`veyveytool_fight::outline`]
//! has words for. All others keep their number: `f7091(2, 0, 1)`.
mod expr;
mod machine;
mod params;
mod print;
mod structure;
mod tidy;

#[cfg(test)]
mod tests;

pub use expr::Expr;
pub use machine::Action;
pub use print::group_name;
pub use structure::{Arm, Block, During, Kind, Stat};

use machine::Group;
use params::{Roles, argument};
use std::collections::{BTreeMap, BTreeSet};
use veyveytool_esd::Esd;

/// A state group as a function.
#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub group: i64,
    pub params: Vec<String>,
    pub body: Block,
}

/// All groups of a script, in the order of their numbers.
#[derive(Clone, Debug, Default)]
pub struct Code {
    pub functions: Vec<Function>,
    roles: Roles,
}

/// Groups from here on are parts of others; the ones below are the modes an
/// enemy can be in.
const PARTS: i64 = 1_000_000;

/// Whether the group is a mode, which nothing waits for.
pub(crate) fn is_mode(group: i64) -> bool {
    group < PARTS
}

/// Every group that is run, with how many arguments and whether its result is
/// looked at.
fn calls(groups: &BTreeMap<i64, Group>) -> BTreeMap<i64, (usize, bool)> {
    let mut calls: BTreeMap<i64, (usize, bool)> = BTreeMap::new();
    let nodes = groups.values().flat_map(|group| group.nodes.values());
    for node in nodes {
        let Some((_, group, args)) = &node.run else {
            continue;
        };
        let (count, looks) = calls.entry(*group).or_default();
        *count = (*count).max(args.len());
        *looks |= node.ways.iter().any(|way| {
            let mut found = false;
            (way.when).visit(&mut |part| {
                found |= matches!(part, Expr::Result | Expr::Returned(_));
            });
            found
        });
    }
    calls
}

/// How many arguments a group reads.
fn reads(group: &Group) -> usize {
    let mut most = 0;
    let mut look = |expr: &Expr| {
        expr.visit(&mut |part| most = most.max(argument(part).map_or(0, |index| index + 1)));
    };
    for node in group.nodes.values() {
        let actions = node.entry.iter().chain(&node.during);
        let actions = actions.chain(node.ways.iter().flat_map(|way| &way.then));
        actions.for_each(|action| action.visit(&mut look));
        if let Some((.., args)) = &node.run {
            args.iter().for_each(&mut look);
        }
        for way in &node.ways {
            look(&way.when);
            if let machine::To::Return(value) = &way.to {
                look(value);
            }
        }
    }
    most
}

impl Code {
    pub fn new(esd: &Esd) -> Self {
        let returns = machine::returns(esd);
        let groups: BTreeMap<i64, Group> = (esd.groups.iter())
            .filter_map(|(id, states)| Some((*id, Group::read(states, &returns)?)))
            .collect();
        let roles = params::roles(&groups);
        let calls = calls(&groups);
        let none = BTreeMap::new();
        let function = |id: &i64| {
            let Some(group) = groups.get(id) else {
                return Function {
                    group: *id,
                    params: Vec::new(),
                    body: Block::new(),
                };
            };
            let (given, looks) = calls.get(id).copied().unwrap_or_default();
            // The same value every time says no more than that it is over.
            let values = returns.get(id).and_then(Option::as_ref);
            let says = looks && values.map_or(0, BTreeSet::len) != 1;
            let mut body = structure::structure(group);
            if !says {
                forget_values(&mut body);
            }
            let body = tidy::tidy(body, |kind| match kind {
                Kind::Return(None) => true,
                Kind::Forever(during) => is_mode(*id) && during.is_empty(),
                _ => false,
            });
            let count = reads(group).max(given).min(64);
            Function {
                group: *id,
                params: params::names(count, roles.get(id).unwrap_or(&none)),
                body,
            }
        };
        let functions = esd.groups.keys().map(function).collect();
        Self { functions, roles }
    }
}

/// Returns without a value.
fn forget_values(block: &mut Block) {
    for stat in block {
        match &mut stat.kind {
            Kind::Return(value) => *value = None,
            Kind::If {
                arms, otherwise, ..
            } => {
                for arm in arms {
                    forget_values(&mut arm.body);
                }
                forget_values(otherwise);
            }
            Kind::While { body, .. } | Kind::Repeat { body, .. } => forget_values(body),
            _ => {}
        }
    }
}
