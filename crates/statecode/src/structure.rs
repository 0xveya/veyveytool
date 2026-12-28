//! States in the order of code: one that is only reached from one place stands
//! there, those that go back become loops, and what several lead to follows
//! behind them. Only what is left is jumped to.
use crate::expr::Expr;
use crate::machine::{Action, Group, Node, Run, To, Way};
use std::collections::{BTreeMap, BTreeSet};

pub type Block = Vec<Stat>;

/// Statements that do the same are equal, whichever state they are from.
#[derive(Clone, Debug)]
pub struct Stat {
    /// The state it is from.
    pub state: i64,
    /// Whether the state begins with it.
    pub enters: bool,
    pub kind: Kind,
}

impl PartialEq for Stat {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
    }
}

#[derive(Clone, Debug)]
pub struct Arm {
    pub state: i64,
    pub when: Expr,
    pub body: Block,
}

impl PartialEq for Arm {
    fn eq(&self, other: &Self) -> bool {
        self.when == other.when && self.body == other.body
    }
}

/// How something waits: what it does again and again meanwhile.
pub type During = Vec<Action>;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Do(Action),
    /// Runs another group until it is over. Whether its result is looked at.
    Call {
        group: i64,
        args: Vec<Expr>,
        result: bool,
    },
    /// Runs another group beside what follows, until the state is left.
    Start {
        group: i64,
        args: Vec<Expr>,
    },
    If {
        /// Waits until one of the arms holds.
        waits: Option<During>,
        arms: Vec<Arm>,
        otherwise: Block,
    },
    /// Waits until it holds.
    Until {
        during: During,
        when: Expr,
    },
    /// Stays there and does this.
    Forever(During),
    /// While it holds, checked before each round.
    While {
        when: Expr,
        body: Block,
    },
    /// Until it holds, checked after each round.
    Repeat {
        body: Block,
        until: Expr,
    },
    Break,
    Goto(i64),
    Label(i64),
    /// Nothing for a value that nobody looks at.
    Return(Option<Expr>),
}

/// What comes after a part of the code by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    State(i64),
    /// The end of the function.
    End,
}

struct Flow<'a> {
    group: &'a Group,
    /// The states in reverse postorder from the entry.
    order: Vec<i64>,
    position: BTreeMap<i64, usize>,
    /// The closest state every way to it leads through.
    above: BTreeMap<i64, i64>,
    /// The states of each loop by the one it begins with.
    loops: BTreeMap<i64, BTreeSet<i64>>,
    /// How often each state is gone on to, without going back.
    entered: BTreeMap<i64, usize>,
}

fn targets(node: &Node) -> impl DoubleEndedIterator<Item = i64> {
    node.ways.iter().filter_map(|way| match way.to {
        To::State(to) => Some(to),
        _ => None,
    })
}

impl<'a> Flow<'a> {
    fn new(group: &'a Group) -> Self {
        let mut order = Vec::new();
        let mut seen = BTreeSet::from([group.entry]);
        // A state and those it leads to that were not looked at yet. The first
        // of them comes first in the end.
        let next = |id: i64| targets(&group.nodes[&id]).collect::<Vec<_>>();
        let mut stack = vec![(group.entry, next(group.entry))];
        while let Some((id, left)) = stack.last_mut() {
            match left.pop() {
                Some(to) if seen.insert(to) => stack.push((to, next(to))),
                Some(_) => {}
                None => {
                    order.push(*id);
                    stack.pop();
                }
            }
        }
        order.reverse();
        let position: BTreeMap<i64, usize> = order.iter().copied().zip(0..).collect();
        let mut flow = Self {
            group,
            order,
            position,
            above: BTreeMap::new(),
            loops: BTreeMap::new(),
            entered: BTreeMap::new(),
        };
        flow.dominate();
        flow.find_loops();
        flow
    }

    fn edges(&self) -> impl Iterator<Item = (i64, i64)> {
        let from = |id: &i64| {
            let id = *id;
            targets(&self.group.nodes[&id]).map(move |to| (id, to))
        };
        self.order.iter().flat_map(from)
    }

    fn dominate(&mut self) {
        let edges: Vec<(i64, i64)> = self.edges().collect();
        let entry = self.group.entry;
        let mut above = BTreeMap::from([(entry, entry)]);
        loop {
            let mut changed = false;
            for id in &self.order[1..] {
                let mut common: Option<i64> = None;
                for (from, _) in edges.iter().filter(|(_, to)| to == id) {
                    if !above.contains_key(from) {
                        continue;
                    }
                    let Some(mut a) = common else {
                        common = Some(*from);
                        continue;
                    };
                    let mut b = *from;
                    while a != b {
                        while self.position[&a] > self.position[&b] {
                            a = above[&a];
                        }
                        while self.position[&b] > self.position[&a] {
                            b = above[&b];
                        }
                    }
                    common = Some(a);
                }
                if let Some(common) = common {
                    changed |= above.insert(*id, common) != Some(common);
                }
            }
            if !changed {
                break;
            }
        }
        self.above = above;
    }

    /// Whether every way to `id` leads through `over`.
    fn leads_through(&self, over: i64, mut id: i64) -> bool {
        while id != over {
            let above = self.above[&id];
            if above == id {
                return false;
            }
            id = above;
        }
        true
    }

    fn find_loops(&mut self) {
        let edges: Vec<(i64, i64)> = self.edges().collect();
        for (from, to) in &edges {
            if !self.leads_through(*to, *from) {
                *self.entered.entry(*to).or_default() += 1;
                continue;
            }
            let mut inside = std::mem::take(self.loops.entry(*to).or_default());
            inside.insert(*to);
            let mut open = vec![*from];
            while let Some(id) = open.pop() {
                if inside.insert(id) {
                    let before = edges.iter().filter(|(_, to)| *to == id);
                    open.extend(before.map(|(from, _)| *from));
                }
            }
            self.loops.insert(*to, inside);
        }
    }

    /// The outermost loop that `inner` is in and `outer` isn't.
    fn loop_left(&self, inner: i64, outer: i64) -> Option<i64> {
        let left = self.loops.iter().filter(|(begin, inside)| {
            inside.contains(&inner)
                && !inside.contains(&outer)
                && self.leads_through(**begin, inner)
        });
        left.map(|(begin, _)| *begin)
            .min_by_key(|begin| self.position[begin])
    }

    fn innermost(&self, id: i64) -> Option<i64> {
        let around = self.loops.iter().filter(|(_, inside)| inside.contains(&id));
        around
            .min_by_key(|(_, inside)| inside.len())
            .map(|(begin, _)| *begin)
    }

    /// Whether anything goes on from the loop to a state outside that every way
    /// into the loop doesn't lead to.
    fn leaves_to_others(&self, begin: i64, inside: &BTreeSet<i64>) -> bool {
        self.edges().any(|(from, to)| {
            inside.contains(&from) && !inside.contains(&to) && !self.leads_through(begin, to)
        })
    }
}

struct Writer<'a> {
    flow: &'a Flow<'a>,
    /// What follows a state, for those that several lead to.
    behind: BTreeMap<i64, Vec<i64>>,
    /// What follows a loop.
    after: BTreeMap<i64, Vec<i64>>,
    /// Those that stand behind something, not where they are gone on to.
    apart: BTreeSet<i64>,
    /// What comes after each loop around the code that is written.
    breaks: Vec<Next>,
}

/// The states of `group` as code.
pub(crate) fn structure(group: &Group) -> Block {
    let flow = Flow::new(group);
    let mut writer = Writer {
        flow: &flow,
        behind: BTreeMap::new(),
        after: BTreeMap::new(),
        apart: BTreeSet::new(),
        breaks: Vec::new(),
    };
    writer.place();
    writer.tree(group.entry, Next::End)
}

impl Writer<'_> {
    /// Says where those states stand that several lead to.
    fn place(&mut self) {
        let flow = self.flow;
        for id in flow.order.iter().skip(1) {
            if flow.entered.get(id).copied().unwrap_or_default() < 2 {
                continue;
            }
            let above = flow.above[id];
            match flow.loop_left(above, *id) {
                Some(begin) => self.after.entry(begin).or_default().push(*id),
                None => self.behind.entry(above).or_default().push(*id),
            }
            self.apart.insert(*id);
        }
        // A loop with nothing behind it is followed by what it ends with.
        for (begin, inside) in &flow.loops {
            if self.after.contains_key(begin) || flow.leaves_to_others(*begin, inside) {
                continue;
            }
            let ends = flow.edges().filter(|(from, to)| {
                inside.contains(from)
                    && !inside.contains(to)
                    && !self.apart.contains(to)
                    && flow.loop_left(*from, *to) == Some(*begin)
                    && flow.innermost(*from) == Some(*begin)
            });
            let size = |id: i64| {
                let below = flow.order.iter().filter(|it| flow.leads_through(id, **it));
                below.count()
            };
            let last = ends.map(|(_, to)| to).max_by_key(|to| size(*to));
            if let Some(last) = last {
                self.after.insert(*begin, vec![last]);
                self.apart.insert(last);
            }
        }
    }

    /// The state and everything behind it.
    fn tree(&mut self, id: i64, next: Next) -> Block {
        let behind = self.behind.remove(&id).unwrap_or_default();
        let after = self.after.remove(&id).unwrap_or_default();
        let label = Stat {
            state: id,
            enters: false,
            kind: Kind::Label(id),
        };
        let mut out = vec![label];
        if self.flow.loops.contains_key(&id) {
            let then = after.first().map_or(next, |id| Next::State(*id));
            self.breaks.push(then);
            let body = self.with(id, &behind, Next::State(id));
            self.breaks.pop();
            out.push(Stat {
                state: id,
                enters: false,
                kind: Kind::While {
                    when: Expr::Number(1.),
                    body,
                },
            });
        } else {
            debug_assert!(after.is_empty(), "only loops are left");
            out.extend(self.with(id, &behind, next));
        }
        self.each(&after, next, &mut out);
        out
    }

    /// The state itself, then those `behind` it.
    fn with(&mut self, id: i64, behind: &[i64], next: Next) -> Block {
        let then = behind.first().map_or(next, |id| Next::State(*id));
        let mut out = self.state(id, then);
        self.each(behind, next, &mut out);
        out
    }

    fn each(&mut self, ids: &[i64], next: Next, out: &mut Block) {
        for (at, id) in ids.iter().enumerate() {
            let then = ids.get(at + 1).map_or(next, |id| Next::State(*id));
            let part = self.tree(*id, then);
            out.extend(part);
        }
    }

    fn state(&mut self, id: i64, next: Next) -> Block {
        let node = &self.flow.group.nodes[&id];
        let stat = |kind| Stat {
            state: id,
            enters: false,
            kind,
        };
        let mut out: Block = Vec::new();
        out.extend(node.entry.iter().cloned().map(Kind::Do).map(stat));
        if let Some((run, group, args)) = &node.run {
            let (group, args) = (*group, args.clone());
            let result = node.ways.iter().any(|way| way.when.has(&Expr::Result));
            out.push(stat(match run {
                Run::Waits => Kind::Call {
                    group,
                    args,
                    result,
                },
                Run::Starts => Kind::Start { group, args },
            }));
        }
        let mut ways = node.ways.as_slice();
        let during = node.during.clone();
        if ways.is_empty() {
            out.push(stat(Kind::Forever(during)));
        } else if node.waits {
            let arms = self.arms(id, ways, next);
            out.push(stat(Kind::If {
                waits: Some(during),
                arms,
                otherwise: Vec::new(),
            }));
        } else {
            out.extend(during.into_iter().map(Kind::Do).map(stat));
            let last = ways.split_off_last();
            let arms = self.arms(id, ways, next);
            let otherwise = last.map_or_else(Vec::new, |way| self.way(id, way, next));
            if arms.is_empty() {
                out.extend(otherwise);
            } else {
                out.push(stat(Kind::If {
                    waits: None,
                    arms,
                    otherwise,
                }));
            }
        }
        if let Some(first) = out.first_mut() {
            first.enters |= first.state == id;
        }
        out
    }

    fn arms(&mut self, id: i64, ways: &[Way], next: Next) -> Vec<Arm> {
        let mut arms = Vec::with_capacity(ways.len());
        for way in ways {
            arms.push(Arm {
                state: id,
                when: way.when.clone(),
                body: self.way(id, way, next),
            });
        }
        arms
    }

    fn way(&mut self, from: i64, way: &Way, next: Next) -> Block {
        let stat = |kind| Stat {
            state: from,
            enters: false,
            kind,
        };
        let mut out: Block = way.then.iter().cloned().map(Kind::Do).map(stat).collect();
        match &way.to {
            To::Return(value) => out.push(stat(Kind::Return(Some(value.clone())))),
            To::Nowhere => out.push(stat(Kind::Forever(Vec::new()))),
            To::State(to) => {
                let goes_back = self.flow.leads_through(*to, from);
                if next == Next::State(*to) {
                } else if !goes_back && !self.apart.contains(to) {
                    out.extend(self.tree(*to, next));
                } else if self.breaks.last() == Some(&Next::State(*to)) {
                    out.push(stat(Kind::Break));
                } else {
                    out.push(stat(Kind::Goto(*to)));
                }
            }
        }
        out
    }
}
