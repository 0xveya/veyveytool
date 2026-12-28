//! Dark Souls II, whose scripts are states instead of functions: what a state
//! does, asks one question after another, and to which state it goes on.
use super::{Builder, Item, Outline};
use crate::chart::{Action, Block, Condition, Exit, Id, Page, Step};
use crate::expr::{self, Bin, Expr};
use crate::human;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const GROUP: &str = "StateGroup_";

impl Page {
    /// Whether its blocks are states with a number, not lines of a function.
    pub fn has_states(&self) -> bool {
        self.function.starts_with(GROUP)
    }
}

/// Questions that are always answered yes: one that isn't any, and whether the
/// state has begun.
const ALWAYS: [&str; 3] = ["1", "f3() > 0", "(f3() > 0) != 0"];

/// What the game answers with yes or no. `{}` is what it is asked with.
const FACTS: [(u32, &str, &str); 56] = [
    (5000, "Ready to attack", "Not ready to attack"),
    // Every attack is asked for and then waited for until this is over.
    (5001, "Attacking", "Not attacking"),
    (5003, "Dodging", "Not dodging"),
    (5004, "Defending", "Not defending"),
    (5005, "Taking damage", "Not taking damage"),
    (5010, "Attack failed", "Attack not failed"),
    (5011, "Waiting", "Not waiting"),
    (5013, "In a dash", "Not in a dash"),
    (5014, "Spells not allowed", "Spells allowed"),
    (5015, "Has to chase", "No need to chase"),
    (5023, "Stunned", "Not stunned"),
    (5050, "Target status: {}", "Target status not: {}"),
    (5052, "Projectile check {}", "Projectile check not {}"),
    (5054, "Own status: {}", "Own status not: {}"),
    (5060, "Using an object", "Using no object"),
    (5061, "Object in use", "Object not in use"),
    (5063, "Object use failed", "Object use not failed"),
    (5065, "Starting up", "Not starting up"),
    (5072, "Special effect {}", "No special effect {}"),
    (5078, "Phantom ready", "Phantom not ready"),
    (5079, "Can summon a phantom", "Can't summon a phantom"),
    (5080, "On screen", "Off screen"),
    (5091, "Action {} possible", "Action {} not possible"),
    (5092, "Touches the target", "Not touching the target"),
    (5093, "Can grab the target", "Can't grab the target"),
    (5103, "Target weapon ranged", "Target weapon not ranged"),
    (5204, "Guard worked", "Guard didn't work"),
    (5602, "Path found", "No path found"),
    (5605, "Path ends at target", "Path doesn't end at target"),
    (5620, "Can't move on", "Can move on"),
    (5621, "On the ground", "Off the ground"),
    (5622, "Turning fast", "Not turning fast"),
    (5640, "Object {} in the way", "No object {} in the way"),
    (5641, "Has to climb a ladder", "No ladder to climb"),
    (5642, "Has to leave the ladder", "No ladder to leave"),
    (5643, "On walkable ground", "Off walkable ground"),
    (5646, "Has to get off a wall", "No wall to get off"),
    (
        5647,
        "Someone above on the ladder",
        "Nobody above on the ladder",
    ),
    (
        5648,
        "Someone below on the ladder",
        "Nobody below on the ladder",
    ),
    (5903, "Spawn flag {} on", "Spawn flag {} off"),
    (5909, "Spawn flag {} on", "Spawn flag {} off"),
    (5910, "Boss fight running", "No boss fight running"),
    (7080, "Something in the way", "Nothing in the way"),
    (7082, "Wall in front", "No wall in front"),
    (7083, "Object in front", "No object in front"),
    (7086, "Search failed", "Search not failed"),
    (7092, "Has a movement area", "Has no movement area"),
    (7120, "Target out of sight", "Target in sight"),
    (7200, "On the same ladder", "Not on the same ladder"),
    (7201, "Above on the ladder", "Not above on the ladder"),
    (7202, "Below on the ladder", "Not below on the ladder"),
    (7300, "Has a goal", "Has no goal"),
    (7301, "Goal type: {}", "Goal type not: {}"),
    (7302, "Locked on", "Not locked on"),
    (7303, "Search over", "Search not over"),
    (5202, "Got over the damage", "Not over the damage"),
];

/// What the game answers with a number.
const VALUES: [(u32, &str); 37] = [
    (1, "Roll #{}"),
    (2, "Timer #{}"),
    (3, "Time in this state"),
    (4, "random {}"),
    (5008, "Hits of the combo"),
    (5009, "Kinds of damage {}"),
    (5017, "chase distance"),
    (5022, "Kind of dodge"),
    (5077, "First state"),
    (5100, "Weapon"),
    (5201, "Damage taken {}"),
    (5209, "Hit points"),
    (5212, "Damage to objects"),
    (5213, "Damage to the map"),
    (5600, "Path search"),
    (5603, "Path left"),
    (5604, "Angle to the path"),
    (5607, "Distance to the path"),
    (5608, "Height to the path"),
    (5644, "Distance to the ground's center"),
    (5645, "Distance to the next ground's center"),
    (5700, "Group flag {}"),
    (5702, "Place in the group"),
    (5703, "Group size"),
    (5706, "Members with flag {}"),
    (5707, "Distance to member {}"),
    (5708, "Angle to member {}"),
    (5900, "Counter #{}"),
    (5901, "Mode"),
    (5908, "Wait time"),
    (7002, "Angle to target"),
    (7005, "Angle from target"),
    (7006, "Flat distance"),
    (7007, "Height difference"),
    (7008, "Target HP"),
    (7010, "Distance to its place"),
    // To the right of it, up and ahead.
    (7016, "Distance to the spot {}"),
];

/// Commands that make the enemy do something.
const COMMANDS: [(u32, &str); 23] = [
    (5205, "Shoot"),
    (5206, "Defend"),
    (5207, "Cancel the attack"),
    (5208, "Cancel the combo"),
    (5210, "Change weapon"),
    (5221, "Dodge"),
    (5251, "Leave the object"),
    (5253, "Use the object"),
    (5421, "Stop moving"),
    (5505, "Walk, facing the target"),
    (5506, "Walk the path, facing the target"),
    (5535, "Dash, facing the target"),
    (5536, "Dash the path, facing the target"),
    (5565, "Strafe, facing the target"),
    (5800, "Look for a path"),
    // Asked for until the angle to the target is small.
    (5903, "Turn to the target"),
    (5904, "Turn to the path"),
    (7009, "Forget the target"),
    (7010, "Remember the target"),
    (7011, "Take the remembered target"),
    (7013, "Choose a target"),
    (7301, "Lock on"),
    (7302, "Stop locking on"),
];

/// Words as a name in code: "Distance to member {}" is `DistanceToMember`.
fn code_name(words: &str) -> String {
    let words = words.replace("'s", "s").replace("'t", "t");
    let words = words.split(|c: char| !c.is_ascii_alphanumeric());
    let words = words.filter(|word| !matches!(*word, "" | "a" | "an" | "the"));
    let mut out = String::new();
    for word in words {
        let (first, rest) = word.split_at(1);
        out.push_str(&first.to_ascii_uppercase());
        out.push_str(rest);
    }
    out
}

/// The name of what the game answers, for code: `f5000()` is `ReadyToAttack()`.
pub fn query_name(id: u32) -> Option<String> {
    let fact = FACTS.iter().map(|(id, words, _)| (id, words));
    let value = VALUES.iter().map(|(id, words)| (id, words));
    let (_, words) = fact.chain(value).find(|(known, _)| **known == id)?;
    Some(code_name(words))
}

/// Whether the game is known to answer with a number, not with yes or no.
pub fn answers_number(id: u32) -> bool {
    VALUES.iter().any(|(known, _)| *known == id)
}

/// The name of a command, for code: `1:5221(…)` is `Dodge(…)`.
pub fn command_name(id: u32) -> Option<String> {
    let (_, words) = COMMANDS.iter().find(|(known, _)| *known == id)?;
    Some(code_name(words))
}

/// Commands a reader learns nothing from: messages for the developers, and
/// failures that are forgotten.
const SILENT: [u32; 7] = [90, 91, 92, 93, 5230, 5232, 5420];

/// The number of a query, `f5000`.
fn query(name: &Expr) -> Option<u32> {
    let Expr::Name(name) = name else { return None };
    name.strip_prefix('f')?.parse().ok()
}

fn list(args: &[Expr]) -> String {
    args.iter().map(name).collect::<Vec<_>>().join(", ")
}

/// A value as it is written in a question.
fn name(value: &Expr) -> String {
    match value {
        Expr::Num(number) => expr::num(*number),
        Expr::Call(call, args) => {
            if matches!(&**call, Expr::Name(name) if name == "id") {
                return format!("argument {}", list(args));
            }
            let known = query(call).and_then(|id| VALUES.iter().find(|(known, _)| *known == id));
            match known {
                Some((_, words)) => words.replace("{}", &list(args)),
                None => format!("{}({})", call.text(), list(args)),
            }
        }
        Expr::Bin(op @ (Bin::Add | Bin::Sub | Bin::Mul | Bin::Div), left, right) => {
            let op = match op {
                Bin::Add => "+",
                Bin::Sub => "-",
                Bin::Mul => "×",
                _ => "/",
            };
            format!("{} {op} {}", name(left), name(right))
        }
        value => value.text(),
    }
}

/// Whether it is answered with yes or no.
fn is_fact(asked: &Expr) -> bool {
    match asked {
        Expr::Bin(op, ..) => !matches!(op, Bin::Add | Bin::Sub | Bin::Mul | Bin::Div),
        Expr::Not(_) => true,
        Expr::Call(call, _) => query(call).is_some_and(|id| !answers_number(id)),
        _ => false,
    }
}

fn said(asked: &Expr, not: bool) -> Option<String> {
    Some(match asked {
        Expr::Not(asked) => said(asked, !not)?,
        Expr::Num(number) => match (*number != 0.) != not {
            true => "Always".into(),
            false => "Never".into(),
        },
        // Every answer is compared with 0 or 1.
        Expr::Bin(op @ (Bin::Eq | Bin::Ne), asked, answer)
            if is_fact(asked)
                && matches!(**answer, Expr::Num(answer) if answer == 0. || answer == 1.) =>
        {
            let yes = matches!(**answer, Expr::Num(answer) if answer == 1.);
            said(asked, ((*op == Bin::Eq) == yes) == not)?
        }
        Expr::Bin(op, left, right) => {
            let op = if not {
                super::asked::opposite(*op)?
            } else {
                *op
            };
            let result = matches!(&**left, Expr::Name(name) if name == "call_result");
            let ongoing = matches!(&**right, Expr::Name(name) if name == "call_ongoing");
            match (result, ongoing, op) {
                (true, true, Bin::Ne) => "Finished".into(),
                (true, true, Bin::Eq) => "Still running".into(),
                (true, false, op) => {
                    format!("Result {} {}", super::asked::written(op), name(right))
                }
                _ => {
                    let op = super::asked::written(op);
                    format!("{} {op} {}", name(left), name(right))
                }
            }
        }
        Expr::Call(call, args) => {
            let id = query(call)?;
            match FACTS.iter().find(|(known, ..)| *known == id) {
                Some((_, yes, no)) => if not { no } else { yes }.replace("{}", &list(args)),
                None if not => format!("Not: {}", name(asked)),
                None => name(asked),
            }
        }
        _ => return None,
    })
}

/// The fact in a question of a state, or its opposite. `None` if it isn't one.
pub(super) fn asked(text: &str, not: bool) -> Option<String> {
    // `f5000(`, not a part of a longer name.
    let is_query = |(at, _): (usize, &str)| {
        !text[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_')
            && text[at + 1..].starts_with(|c: char| c.is_ascii_digit())
    };
    if text != "1" && !text.contains("call_result") && !text.match_indices('f').any(is_query) {
        return None;
    }
    said(&expr::expr(&text.replace("!=", "~=")), not)
}

/// What a script calls a number that it keeps: `f5900(3)` is `#3`.
pub(super) fn memory(key: &str) -> Option<String> {
    match key {
        "f5901()" => Some("Mode".into()),
        "f5100()" => Some("Weapon".into()),
        key => {
            let index = key.strip_prefix("f5900(")?.strip_suffix(')')?;
            Some(format!("#{index}"))
        }
    }
}

/// A command `1:5300(0, 39)`: its bank, its number and what is given to it.
fn command(text: &str) -> Option<(u32, u32, &str)> {
    let (bank, rest) = text.split_once(':')?;
    let (id, args) = rest.split_once('(')?;
    let bank = bank.parse().ok()?;
    Some((bank, id.parse().ok()?, args.strip_suffix(')')?))
}

pub(super) fn is_silent(text: &str) -> bool {
    command(text).is_some_and(|(bank, id, _)| matches!(bank, 1 | 5) && SILENT.contains(&id))
}

/// A command in words, `None` if it isn't one.
pub(super) fn does(text: &str) -> Option<String> {
    let (bank, id, args) = command(text)?;
    let Expr::Call(_, args) = expr::expr(&format!("command({args})")) else {
        return None;
    };
    let with = |what: &str| match list(&args) {
        args if args.is_empty() => what.to_owned(),
        args => format!("{what} ({args})"),
    };
    let args = args.iter().map(name).collect::<Vec<_>>();
    Some(match (bank, id) {
        (6, group) => with(&format!("Run {}", human::esd_group(&group.to_string()))),
        (1 | 5, 1) => {
            let [slot, from, to] = args.as_slice() else {
                return None;
            };
            match from == to {
                true => format!("Set roll #{slot} to {from}"),
                false => format!("Roll #{slot} from {from} to {to}"),
            }
        }
        (1 | 5, 2) => format!("Start timer #{}", args.join(", ")),
        (1 | 5, 5300) => format!("Set counter #{} to {}", args.first()?, args.get(1)?),
        (1 | 5, 5301) => format!("Set mode to {}", args.first()?),
        (1 | 5, id) => match COMMANDS.iter().find(|(known, _)| *known == id) {
            Some((_, words)) => with(words),
            None => text.to_owned(),
        },
        _ => text.to_owned(),
    })
}

/// One state as a page of its own, in the order it is gone through.
struct State<'a> {
    page: &'a Page,
    number: usize,
    /// The blocks that are read, last one first.
    order: Vec<usize>,
}

impl State<'_> {
    /// Where a block goes on, without questions that are always answered yes.
    fn exit(&self, block: &Block) -> Exit {
        match &block.exit {
            Exit::Branch {
                condition: Condition::Other(always),
                yes,
                ..
            } if ALWAYS.contains(&always.as_str()) => Exit::Goto(*yes),
            exit => exit.clone(),
        }
    }

    fn is_mine(&self, id: usize) -> bool {
        (self.page.blocks.get(&id)).is_some_and(|block| block.start == self.number)
    }

    fn read(&mut self, id: usize, seen: &mut Vec<usize>) {
        if seen.contains(&id) || !self.is_mine(id) {
            return;
        }
        seen.push(id);
        match self.exit(&self.page.blocks[&id]) {
            Exit::Return => {}
            Exit::Goto(to) => self.read(to, seen),
            Exit::Branch { yes, no, .. } => {
                self.read(no, seen);
                self.read(yes, seen);
            }
        }
        self.order.push(id);
    }

    fn outline(mut self, entry: usize) -> Outline {
        self.read(entry, &mut Vec::new());
        self.order.reverse();
        let count = self.order.len();
        let position: BTreeMap<usize, usize> = self.order.iter().copied().zip(0..).collect();
        // Another state, once per way there, and waiting for the next look.
        let mut others: Vec<usize> = Vec::new();
        let mut blocks: BTreeMap<usize, Block> = BTreeMap::new();
        const WAIT: usize = usize::MAX;
        for (at, id) in self.order.iter().enumerate() {
            let mut to = |target: usize| match position.get(&target) {
                Some(next) if *next > at => *next,
                Some(_) => WAIT,
                None => {
                    others.push(target);
                    count + others.len() - 1
                }
            };
            let block = &self.page.blocks[id];
            let exit = match self.exit(block) {
                Exit::Goto(next) => Exit::Goto(to(next)),
                Exit::Branch {
                    condition,
                    yes,
                    no,
                    tests,
                } => Exit::Branch {
                    condition,
                    yes: to(yes),
                    no: to(no),
                    tests,
                },
                Exit::Return => Exit::Return,
            };
            let steps = block.steps.clone();
            blocks.insert(
                at,
                Block {
                    steps,
                    exit,
                    ..*block
                },
            );
        }
        let empty = |id: usize, steps| Block {
            id: Id { page: 0, block: id },
            start: 0,
            end: 0,
            steps,
            exit: Exit::Return,
        };
        // A step, so that it isn't left out.
        let leaves = Step {
            text: String::new(),
            action: Action::Pick,
        };
        for index in 0..others.len() {
            let id = count + index;
            blocks.insert(id, empty(id, vec![leaves.clone()]));
        }
        blocks.insert(WAIT, empty(WAIT, vec![]));
        let page = Page {
            function: self.page.function.clone(),
            line: 0,
            entry: 0,
            blocks,
        };
        let mut items = Builder::new(&page).from(0, Some(WAIT));
        self.back(&mut items, &others);
        items
    }

    /// The numbers its blocks have on the page.
    fn back(&self, items: &mut Outline, others: &[usize]) {
        let count = self.order.len();
        for item in items.iter_mut() {
            match item {
                Item::Do { block, .. } | Item::Jump { to: block } if *block >= count => {
                    let block = others[*block - count];
                    let state = self.page.blocks.get(&block).map_or(0, |block| block.start);
                    *item = Item::Go { state, back: false };
                }
                Item::Do { block, .. } | Item::Jump { to: block } => *block = self.order[*block],
                Item::Ask { block, yes, no } => {
                    *block = self.order[*block];
                    self.back(yes, others);
                    self.back(no, others);
                }
                Item::End | Item::Go { .. } | Item::State { .. } => {}
            }
        }
        // It is left there, so nothing has to say that it ends.
        if let Some(at) = (items.iter()).position(|item| matches!(item, Item::Go { .. })) {
            items.truncate(at + 1);
        }
    }
}

/// Where `items` go on in another state, in order.
fn ways(items: &[Item], out: &mut Vec<usize>) {
    for item in items {
        match item {
            Item::Go { state, .. } => out.push(*state),
            Item::Ask { yes, no, .. } => {
                ways(yes, out);
                ways(no, out);
            }
            _ => {}
        }
    }
}

/// Every way to another state changed by `to`.
fn change(items: Outline, to: &mut impl FnMut(usize) -> Outline) -> Outline {
    let mut out = Outline::with_capacity(items.len());
    for item in items {
        match item {
            Item::Go { state, .. } => out.extend(to(state)),
            Item::Ask { block, yes, no } => {
                let (yes, no) = (change(yes, to), change(no, to));
                // Whatever the answer is, the same comes next.
                match yes == no {
                    true => out.extend(yes),
                    false => out.push(Item::Ask { block, yes, no }),
                }
            }
            item => out.push(item),
        }
    }
    out
}

/// What each state of a page does and where it goes on.
struct States {
    entry: usize,
    parts: BTreeMap<usize, Outline>,
}

impl States {
    fn go(state: usize) -> Outline {
        vec![Item::Go { state, back: false }]
    }

    fn change(&mut self, mut to: impl FnMut(usize) -> Outline) {
        for items in self.parts.values_mut() {
            *items = change(std::mem::take(items), &mut to);
        }
    }

    /// Goes past states that only go on to the next one, and ends where one
    /// does nothing but end.
    fn skip_idle(&mut self) {
        let next = |parts: &BTreeMap<usize, Outline>, state: usize| {
            let items = parts.get(&state).map(Vec::as_slice);
            match items {
                Some([Item::Go { state, .. }]) => Some(*state),
                _ => None,
            }
        };
        let last = |parts: &BTreeMap<usize, Outline>, mut state: usize| {
            // Not around in circles.
            for _ in 0..parts.len() {
                match next(parts, state) {
                    Some(to) => state = to,
                    None => break,
                }
            }
            state
        };
        loop {
            let ends: BTreeMap<usize, usize> = (self.parts.keys())
                .map(|state| (*state, last(&self.parts, *state)))
                .collect();
            let over: BTreeSet<usize> = (self.parts.iter())
                .filter(|(_, items)| **items == [Item::End])
                .map(|(state, _)| *state)
                .collect();
            let before = self.parts.clone();
            self.entry = ends.get(&self.entry).copied().unwrap_or(self.entry);
            self.change(|state| match ends.get(&state) {
                Some(state) if over.contains(state) => vec![Item::End],
                Some(state) => Self::go(*state),
                None => Self::go(state),
            });
            // A question that doesn't matter now may have been all of a state.
            if self.parts == before {
                break;
            }
        }
    }

    /// The states that are reached without `except`, as they are run.
    fn order(&self, except: Option<usize>) -> Vec<usize> {
        let mut seen: BTreeSet<usize> = except.into_iter().collect();
        let mut out = Vec::new();
        let next = |state: usize| {
            let mut to = Vec::new();
            if let Some(items) = self.parts.get(&state) {
                ways(items, &mut to);
            }
            to
        };
        // After everything it leads to; the first way is the last one looked
        // at, so that it comes first when all of it is turned around.
        let mut open = Vec::new();
        if seen.insert(self.entry) {
            open.push((self.entry, next(self.entry)));
        }
        while let Some((state, left)) = open.last_mut() {
            match left.pop() {
                Some(to) if seen.insert(to) => open.push((to, next(to))),
                Some(_) => {}
                None => {
                    out.push(*state);
                    open.pop();
                }
            }
        }
        out.reverse();
        out
    }

    /// The states that are written where the only way into them is, and those
    /// of them that go back to their start.
    fn inner(&self) -> (BTreeSet<usize>, BTreeSet<usize>) {
        let order = self.order(None);
        let mut into: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for state in &order {
            let mut to = Vec::new();
            ways(&self.parts[state], &mut to);
            for to in to {
                into.entry(to).or_default().push(*state);
            }
        }
        let (mut inner, mut loops) = (BTreeSet::new(), BTreeSet::new());
        for (state, from) in into {
            // Those that are only reached through it go back to it.
            let others: BTreeSet<usize> = self.order(Some(state)).into_iter().collect();
            let ahead = from.iter().filter(|from| others.contains(from)).count();
            if ahead < from.len() {
                loops.insert(state);
            }
            if ahead == 1 && state != self.entry {
                inner.insert(state);
            }
        }
        (inner, loops)
    }

    fn outline(mut self) -> Outline {
        self.skip_idle();
        let (inner, loops) = self.inner();
        let order = self.order(None);
        let mut writer = Writer {
            parts: self.parts,
            inner,
            loops,
            above: BTreeSet::new(),
        };
        let mut out = Outline::new();
        for state in order {
            if !writer.inner.contains(&state) {
                writer.above.insert(state);
                out.push(Item::State {
                    state,
                    inner: false,
                });
                let items = writer.parts.remove(&state).unwrap_or_default();
                out.extend(writer.write(items));
            }
        }
        out
    }
}

/// Puts the states together, from the top down.
struct Writer {
    /// Those that are not written yet.
    parts: BTreeMap<usize, Outline>,
    inner: BTreeSet<usize>,
    loops: BTreeSet<usize>,
    /// Those with a heading further up.
    above: BTreeSet<usize>,
}

impl Writer {
    fn write(&mut self, items: Outline) -> Outline {
        let mut out = Outline::with_capacity(items.len());
        for item in items {
            match item {
                Item::Go { state, .. } => {
                    let own = self.inner.contains(&state);
                    let Some(items) = own.then(|| self.parts.remove(&state)).flatten() else {
                        let back = self.above.contains(&state);
                        out.push(Item::Go { state, back });
                        continue;
                    };
                    if self.loops.contains(&state) {
                        self.above.insert(state);
                        out.push(Item::State { state, inner: true });
                    }
                    out.extend(self.write(items));
                }
                Item::Ask { block, yes, no } => {
                    let yes = self.write(yes);
                    let no = self.write(no);
                    out.push(Item::Ask { block, yes, no });
                }
                item => out.push(item),
            }
        }
        out
    }
}

/// The states of a page from the first one on, in the order they are run. One
/// with a single way into it stands right there, the others follow with a
/// heading. What nothing leads to is left out.
pub(super) fn outline(page: &Page) -> Outline {
    let mut entries: BTreeMap<usize, usize> = BTreeMap::new();
    for (id, block) in &page.blocks {
        entries.entry(block.start).or_insert(*id);
    }
    let Some(&entry) = entries.keys().next() else {
        return Outline::new();
    };
    let part = |(number, entry): (&usize, &usize)| {
        let state = State {
            page,
            number: *number,
            order: Vec::new(),
        };
        (*number, state.outline(*entry))
    };
    let parts = entries.iter().map(part).collect();
    States { entry, parts }.outline()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_are_facts() {
        for (text, yes, no) in [
            ("f5000() == 1", "Ready to attack", "Not ready to attack"),
            ("f5000() == 0", "Not ready to attack", "Ready to attack"),
            ("f5000() != 0", "Ready to attack", "Not ready to attack"),
            ("f2(3) >= 5", "Timer #3 ≥ 5", "Timer #3 < 5"),
            ("f5900(39) == 1", "Counter #39 = 1", "Counter #39 ≠ 1"),
            ("call_result == call_ongoing", "Still running", "Finished"),
            ("1", "Always", "Never"),
        ] {
            assert_eq!(asked(text, false).as_deref(), Some(yes), "{text}");
            assert_eq!(asked(text, true).as_deref(), Some(no), "{text}");
        }
        for lua in ["ai:IsFinishTimer(3)", "arg0 == 2", "buf5(1) == 2"] {
            assert_eq!(asked(lua, false), None, "{lua}");
        }
    }

    #[test]
    fn words_are_names_in_code() {
        let name = |id| query_name(id).unwrap();
        assert_eq!(name(5000), "ReadyToAttack");
        assert_eq!(name(5050), "TargetStatus");
        assert_eq!(name(5079), "CanSummonPhantom");
        assert_eq!(name(5644), "DistanceToGroundsCenter");
        assert_eq!(query_name(5091).as_deref(), Some("ActionPossible"));
        assert_eq!(query_name(5051), None);
        assert_eq!(command_name(5505).as_deref(), Some("WalkFacingTarget"));
    }

    #[test]
    fn commands_have_words() {
        for (text, words) in [
            ("1:1(0, 1, 100)", "Roll #0 from 1 to 100"),
            ("1:1(0, 7, 7)", "Set roll #0 to 7"),
            ("5:2(3)", "Start timer #3"),
            ("1:5300(39, 1)", "Set counter #39 to 1"),
            ("5:5301(30)", "Set mode to 30"),
            ("6:2147483629(12, 0)", "Run x18 (12, 0)"),
            ("1:5421()", "Stop moving"),
        ] {
            assert_eq!(does(text).as_deref(), Some(words), "{text}");
        }
        assert_eq!(does("ai:SetTimer(3, 5)"), None);
        assert!(is_silent("1:90(1)"));
        assert!(!is_silent("1:5300(39, 1)"));
    }

    fn block(id: usize, state: usize, exit: Exit) -> (usize, Block) {
        let steps = vec![Step {
            text: format!("1:5300({id}, 1)"),
            action: Action::Other,
        }];
        let block = Block {
            id: Id { page: 0, block: id },
            start: state,
            end: state + 1,
            steps,
            exit,
        };
        (id, block)
    }

    fn ask(yes: usize, no: usize) -> Exit {
        Exit::Branch {
            condition: Condition::Other("f5000() == 1".into()),
            yes,
            no,
            tests: Vec::new(),
        }
    }

    #[test]
    fn a_state_says_where_it_goes_on() {
        // State 3 asks until it goes on in state 8, which has no way out.
        let blocks = [
            block(0, 3, Exit::Goto(2)),
            block(1, 8, Exit::Return),
            block(2, 3, ask(3, 4)),
            block(3, 3, Exit::Goto(1)),
            block(4, 3, Exit::Goto(2)),
        ];
        let page = Page {
            function: format!("{GROUP}10"),
            line: 0,
            entry: 0,
            blocks: blocks.into(),
        };
        let items = outline(&page);
        let [
            Item::State { state: 3, .. },
            Item::Do { block: 0, .. },
            Item::Do { block: 2, .. },
            Item::Ask { block: 2, yes, no },
        ] = items.as_slice()
        else {
            panic!("{items:?}");
        };
        assert!(matches!(
            yes.as_slice(),
            [
                Item::Do { block: 3, .. },
                Item::Do { block: 1, .. },
                Item::End
            ]
        ));
        assert!(matches!(no.as_slice(), [Item::Do { block: 4, .. }, ..]));
    }

    #[test]
    fn what_always_holds_is_no_question() {
        let exit = Exit::Branch {
            condition: Condition::Other("(f3() > 0) != 0".into()),
            yes: 1,
            no: 2,
            tests: Vec::new(),
        };
        let page = Page {
            function: format!("{GROUP}10"),
            line: 0,
            entry: 0,
            blocks: [
                block(0, 3, exit),
                block(1, 8, Exit::Return),
                block(2, 3, Exit::Return),
            ]
            .into(),
        };
        let items = outline(&page);
        assert!(
            !items.iter().any(|item| matches!(item, Item::Ask { .. })),
            "{items:?}"
        );
    }

    /// The states with what they do by number: `2 [3 back 2]`.
    fn told(items: &[Item]) -> String {
        let words = items.iter().map(|item| match item {
            Item::State { state, .. } => format!("#{state}"),
            Item::Do { block, .. } => format!("do {block}"),
            Item::Ask { yes, no, .. } => format!("[{} | {}]", told(yes), told(no)),
            Item::Go { state, back: true } => format!("back {state}"),
            Item::Go { state, .. } => format!("to {state}"),
            Item::End => "end".into(),
            Item::Jump { to } => format!("jump {to}"),
        });
        words.collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn a_state_stands_where_the_only_way_into_it_is() {
        // Every state is one block that does something, but for 7, which only
        // goes on, and 9, which only ends.
        let quiet = |(id, mut block): (usize, Block)| {
            block.steps.clear();
            (id, block)
        };
        let page = |blocks: Vec<(usize, Block)>| Page {
            function: format!("{GROUP}10"),
            line: 0,
            entry: 0,
            blocks: blocks.into_iter().collect(),
        };
        let shown = outline(&page(vec![
            block(0, 0, ask(1, 2)),
            block(1, 1, Exit::Goto(7)),
            block(2, 2, ask(4, 5)),
            block(3, 3, Exit::Return),
            block(4, 4, Exit::Goto(2)),
            block(5, 5, ask(3, 9)),
            block(6, 6, Exit::Goto(1)),
            quiet(block(7, 7, Exit::Goto(3))),
            quiet(block(9, 9, Exit::Return)),
        ]));
        assert_eq!(
            told(&shown),
            "#0 do 0 [do 1 to 3 | #2 do 2 [do 4 back 2 | do 5 [to 3 | end]]] #3 do 3 end"
        );
        // Two answers with the same end are no question.
        let shown = outline(&page(vec![
            block(0, 0, ask(1, 2)),
            quiet(block(1, 1, Exit::Goto(3))),
            quiet(block(2, 2, Exit::Goto(3))),
            block(3, 3, Exit::Goto(0)),
        ]));
        assert_eq!(told(&shown), "#0 do 0 do 3 back 0");
    }
}
