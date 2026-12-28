//! What the groups are given: named after what they do with it.
use crate::expr::{COUNTER, DISTANCE, Expr, HP, STATE_TIME, TIMER, compares};
use crate::machine::{ATTACK, Action, Group};
use std::collections::BTreeMap;

/// What a number is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Attack,
    Distance,
    Angle,
    Seconds,
    Hp,
    Counter,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Self::Attack => "attack",
            Self::Distance => "distance",
            Self::Angle => "angle",
            Self::Seconds => "seconds",
            Self::Hp => "hp",
            Self::Counter => "counter",
        }
    }
}

/// What the arguments of each group are for.
pub(crate) type Roles = BTreeMap<i64, BTreeMap<usize, Role>>;

/// The argument it is, by its place.
pub(crate) fn argument(value: &Expr) -> Option<usize> {
    let Expr::Argument(index) = value else {
        return None;
    };
    let index = index.number()?;
    (index >= 0. && index.fract() == 0.).then_some(index as usize)
}

/// What a number compared with the answer to this is.
fn answer(query: &Expr) -> Option<Role> {
    let Expr::Query(id, _) = query else {
        return None;
    };
    Some(match *id {
        DISTANCE | 7006 => Role::Distance,
        7002 | 7005 => Role::Angle,
        STATE_TIME | TIMER => Role::Seconds,
        HP => Role::Hp,
        _ => return None,
    })
}

/// Every group with what it says about its arguments.
struct Reader<'a> {
    known: &'a Roles,
    found: BTreeMap<usize, Option<Role>>,
}

impl Reader<'_> {
    /// An argument that is used for two things has no name.
    fn add(&mut self, value: &Expr, role: Role) {
        match value {
            Expr::Argument(_) => {
                if let Some(index) = argument(value) {
                    let known = self.found.entry(index).or_insert(Some(role));
                    if *known != Some(role) {
                        *known = None;
                    }
                }
            }
            Expr::Binary(op, sides) if !compares(*op) => {
                self.add(&sides.0, role);
                self.add(&sides.1, role);
            }
            _ => {}
        }
    }

    fn expr(&mut self, value: &Expr) {
        let mut found: Vec<(Expr, Role)> = Vec::new();
        value.visit(&mut |part| match part {
            Expr::Binary(op, sides) if compares(*op) => {
                let (left, right) = &**sides;
                found.extend(answer(left).map(|role| (right.clone(), role)));
                found.extend(answer(right).map(|role| (left.clone(), role)));
            }
            Expr::Query(7018, args) => {
                found.extend(args.iter().map(|arg| (arg.clone(), Role::Distance)));
            }
            Expr::Query(7003, args) => {
                found.extend(args.iter().map(|arg| (arg.clone(), Role::Angle)));
            }
            Expr::Query(COUNTER, args) => {
                found.extend(args.iter().map(|arg| (arg.clone(), Role::Counter)));
            }
            _ => {}
        });
        for (value, role) in found {
            self.add(&value, role);
        }
    }

    fn action(&mut self, action: &Action) {
        match action {
            Action::Command { id, args } => {
                if let (ATTACK, Some(attack)) = (*id, args.first()) {
                    self.add(attack, Role::Attack);
                }
                args.iter().for_each(|arg| self.expr(arg));
            }
            Action::Counter { slot, value } => {
                self.add(slot, Role::Counter);
                self.expr(value);
            }
            Action::When(when, action) => {
                self.expr(when);
                self.action(action);
            }
            _ => {}
        }
    }

    fn call(&mut self, group: i64, args: &[Expr]) {
        let known = self.known;
        let roles = known.get(&group);
        for (index, arg) in args.iter().enumerate() {
            if let Some(role) = roles.and_then(|roles| roles.get(&index)) {
                self.add(arg, *role);
            }
        }
    }

    fn group(&mut self, group: &Group) {
        for node in group.nodes.values() {
            let actions = node.entry.iter().chain(&node.during);
            actions.for_each(|action| self.action(action));
            if let Some((_, group, args)) = &node.run {
                self.call(*group, args);
            }
            for way in &node.ways {
                self.expr(&way.when);
                way.then.iter().for_each(|action| self.action(action));
            }
        }
    }
}

/// What the arguments of all groups are for, also where one only hands them on.
pub(crate) fn roles(groups: &BTreeMap<i64, Group>) -> Roles {
    let mut known = Roles::new();
    // Each round follows them through one more group.
    for _ in 0..8 {
        let read = |(id, group): (&i64, &Group)| {
            let mut reader = Reader {
                known: &known,
                found: BTreeMap::new(),
            };
            reader.group(group);
            let found = reader.found.into_iter();
            let found = found.filter_map(|(index, role)| Some((index, role?)));
            (*id, found.collect())
        };
        let next: Roles = groups.iter().map(read).collect();
        if next == known {
            break;
        }
        known = next;
    }
    known
}

/// The names of the arguments of a group, as many as it uses or is given.
pub(crate) fn names(count: usize, roles: &BTreeMap<usize, Role>) -> Vec<String> {
    let mut names: Vec<String> = Vec::with_capacity(count);
    for index in 0..count {
        let Some(role) = roles.get(&index) else {
            names.push(format!("arg{index}"));
            continue;
        };
        let same = roles.range(..index).filter(|(_, other)| *other == role);
        names.push(match same.count() {
            0 => role.name().to_owned(),
            before => format!("{}{}", role.name(), before + 1),
        });
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_for_the_same_are_numbered() {
        let roles = BTreeMap::from([
            (0, Role::Attack),
            (2, Role::Distance),
            (3, Role::Distance),
            (9, Role::Hp),
        ]);
        assert_eq!(
            names(4, &roles),
            ["attack", "arg1", "distance", "distance2"]
        );
    }
}
