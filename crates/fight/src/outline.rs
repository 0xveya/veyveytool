//! A page of a [`Chart`] as nested questions, in the order the script asks
//! them: what is drawn as blocks and as a list.
use crate::chart::{Action, Block, Condition, Exit, Page, Step};
use crate::{Step as Does, eval::Val};
use std::collections::BTreeSet;

mod asked;
mod states;
use asked::asked;
pub use states::{answers_number, command_name, query_name};

/// What a script does one after another.
pub type Outline = Vec<Item>;

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// These steps of a block, the ones worth showing.
    Do {
        block: usize,
        steps: Vec<usize>,
    },
    Ask {
        block: usize,
        yes: Outline,
        no: Outline,
    },
    /// Goes on with a block that is somewhere else already.
    Jump {
        to: usize,
    },
    End,
    /// What follows is done and asked in this state. What is above goes on in
    /// an `inner` one.
    State {
        state: usize,
        inner: bool,
    },
    /// Goes on in another state, or back in one from further up.
    Go {
        state: usize,
        back: bool,
    },
}

/// Whether anything comes after it.
pub fn ends(items: &[Item]) -> bool {
    match items.last() {
        Some(Item::End | Item::Jump { .. } | Item::Go { .. }) => true,
        Some(Item::Ask { yes, no, .. }) => ends(yes) && ends(no),
        _ => false,
    }
}

/// Whether a step tells a reader nothing: preparations that every script has,
/// and values that the questions show where they are used.
fn silent(step: &Step) -> bool {
    match &step.action {
        Action::Observe { .. } | Action::Register { .. } | Action::Default { .. } => true,
        Action::Other => {
            let text = step.text.trim();
            // Tables to fill, and what the questions say when they use it.
            let read = |value: &str| value == "{}" || value.contains(":Get");
            states::is_silent(text)
                || text.contains(":DeleteObserve")
                || text.contains(":AddObserve")
                || text.contains(":ClearSubGoal(")
                || text.starts_with("Init_Pseudo_Global")
                || text.starts_with("Common_Clear_Param")
                || text.starts_with("return")
                || text.starts_with("GetWellSpace_Odds")
                || text.starts_with("Goal.")
                || (text.split_once(" = ")).is_some_and(|(_, value)| read(value))
        }
        _ => false,
    }
}

struct Builder<'a> {
    page: &'a Page,
    /// For each block, the blocks that can come after it.
    after: Vec<BTreeSet<usize>>,
    index: Vec<usize>,
    done: BTreeSet<usize>,
}

fn targets(block: &Block) -> Vec<usize> {
    match block.exit {
        Exit::Return => vec![],
        Exit::Goto(to) => vec![to],
        Exit::Branch { yes, no, .. } => vec![yes, no],
    }
}

impl<'a> Builder<'a> {
    fn new(page: &'a Page) -> Self {
        let index: Vec<usize> = page.blocks.keys().copied().collect();
        let mut builder = Self {
            page,
            after: vec![BTreeSet::new(); index.len()],
            index,
            done: BTreeSet::new(),
        };
        // Blocks are in source order: only a loop goes back.
        for at in (0..builder.index.len()).rev() {
            let id = builder.index[at];
            let mut after = BTreeSet::new();
            for to in targets(&page.blocks[&id]) {
                if to > id {
                    after.extend(builder.reach(to));
                }
            }
            builder.after[at] = after;
        }
        builder
    }

    /// The block and all that can come after it.
    fn reach(&self, id: usize) -> BTreeSet<usize> {
        let mut all = match self.index.binary_search(&id) {
            Ok(at) => self.after[at].clone(),
            Err(_) => BTreeSet::new(),
        };
        all.insert(id);
        all
    }

    /// Whether a step only gives an act no weight that had none.
    fn is_idle(&self, id: usize, index: usize) -> bool {
        let weights = |step: &Step| match &step.action {
            Action::Weight { act, value } => Some((*act, value != "0")),
            _ => None,
        };
        let steps = &self.page.blocks[&id].steps;
        let Some((act, false)) = weights(&steps[index]) else {
            return false;
        };
        let gives = |steps: &[Step]| steps.iter().any(|step| weights(step) == Some((act, true)));
        let mut before = (self.index.iter().zip(&self.after))
            .filter(|(_, after)| after.contains(&id))
            .map(|(before, _)| &self.page.blocks[before].steps[..]);
        !gives(&steps[..index]) && !before.any(gives)
    }

    /// Where both answers of a question meet again.
    fn join(&self, yes: usize, no: usize) -> Option<usize> {
        self.reach(yes)
            .intersection(&self.reach(no))
            .next()
            .copied()
    }

    /// From `id` up to, not including, `stop`.
    fn from(&mut self, mut id: usize, stop: Option<usize>) -> Outline {
        let mut out = Outline::new();
        loop {
            if Some(id) == stop {
                return out;
            }
            let Some(block) = self.page.blocks.get(&id) else {
                return out;
            };
            if !self.done.insert(id) {
                out.push(Item::Jump { to: id });
                return out;
            }
            let steps: Vec<usize> = (block.steps.iter().enumerate())
                .filter(|(index, step)| !silent(step) && !self.is_idle(id, *index))
                .map(|(index, _)| index)
                .collect();
            if !steps.is_empty() {
                out.push(Item::Do { block: id, steps });
            }
            match block.exit {
                Exit::Return => {
                    out.push(Item::End);
                    return out;
                }
                Exit::Goto(to) => id = to,
                Exit::Branch { yes, no, .. } if yes == no => id = yes,
                Exit::Branch { yes, no, .. } => {
                    let join = self.join(yes, no);
                    let until = join.or(stop);
                    let yes = self.from(yes, until);
                    let no = self.from(no, until);
                    if !(yes.is_empty() && no.is_empty()) {
                        out.push(Item::Ask { block: id, yes, no });
                    }
                    match join {
                        Some(join) if join != id => id = join,
                        _ => return out,
                    }
                }
            }
        }
    }
}

/// What a step makes the enemy do, if it does.
pub fn does(action: &Action) -> Option<Does> {
    let number = |args: &[String], index: usize| args.get(index)?.parse::<f64>().ok();
    match action {
        // A group of states, not an attack.
        Action::Goal { goal, .. } if goal.starts_with(states::GROUP) => None,
        Action::Goal { goal, args, .. } => {
            let rest: Vec<Val> = (args.iter().skip(2))
                .map(|arg| arg.parse().map_or(Val::Nil, Val::Num))
                .collect();
            Some(Does::from_goal(goal, number(args, 1), &rest))
        }
        Action::Approach { function, args } => {
            let (run, guard) = match function.as_str() {
                "Approach_Act_Flex" => (4, 6),
                _ => (3, 4),
            };
            Some(Does::Approach {
                stop: number(args, 2),
                run_from: number(args, run),
                guard: number(args, guard),
            })
        }
        _ => None,
    }
}

/// The page from its first block on.
pub fn outline(page: &Page) -> Outline {
    if page.has_states() {
        return states::outline(page);
    }
    Builder::new(page).from(page.entry, None)
}

fn flipped(op: &str) -> Option<&'static str> {
    Some(match op {
        "<" => ">=",
        ">" => "<=",
        "<=" => ">",
        ">=" => "<",
        "==" => "~=",
        "~=" | "!=" => "==",
        _ => return None,
    })
}

/// A share as percent, if it is a plain number.
fn share(value: &str) -> String {
    match value.parse::<f64>() {
        Ok(share) => format!("{}%", (share * 1000.).round() / 10.),
        Err(_) => plain(value),
    }
}

fn side(dir: &str) -> &str {
    match dir {
        "AI_DIR_TYPE_F" => "in front",
        "AI_DIR_TYPE_B" => "behind",
        "AI_DIR_TYPE_L" => "left",
        "AI_DIR_TYPE_R" => "right",
        other => other,
    }
}

fn sign(op: &str) -> &str {
    match op {
        "<=" => "≤",
        ">=" => "≥",
        "==" => "=",
        "~=" | "!=" => "≠",
        op => op,
    }
}

/// `text` with every call of `name` replaced by what `say` makes of its one
/// argument.
fn say_calls(text: &str, name: &str, say: impl Fn(&str) -> String) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(name) {
        let after = &rest[at + name.len()..];
        let argument = (after.strip_prefix('('))
            .and_then(|after| after.split_once(')'))
            .filter(|(argument, _)| !argument.contains(['(', ',']));
        let Some((argument, after)) = argument else {
            out.push_str(&rest[..at + name.len()]);
            rest = after;
            continue;
        };
        out.push_str(&rest[..at]);
        out.push_str(&say(argument));
        rest = after;
    }
    out + rest
}

/// What a number the script remembers is called: `#5`, or its own name.
pub fn memory(key: &str) -> String {
    if let Some(name) = states::memory(key) {
        return name;
    }
    match key.trim_matches('"') {
        name if name.len() < key.len() => name.to_owned(),
        index => format!("#{index}"),
    }
}

/// A value of the script without what only Lua needs.
pub fn plain(text: &str) -> String {
    let text = text.strip_prefix("local ").unwrap_or(text);
    let mut out = text.to_owned();
    for enemy in ["arg0:", "arg1:", "arg2:", "ai:"] {
        out = out.replace(enemy, "");
    }
    for read in ["GetStringIndexedNumber", "GetNumber"] {
        out = say_calls(&out, read, memory);
    }
    out = say_calls(&out, "GetRemainingAttackCoolTime", |attack| {
        format!("cooldown of {attack}")
    });
    out = say_calls(&out, "GetAttackPassedTime", |attack| {
        format!("time since {attack}")
    });
    out = say_calls(&out, "GetTimer", |timer| format!("timer #{timer}"));
    out = say_calls(&out, "GetMapHitRadius", |who| match who {
        "TARGET_SELF" => "its radius".into(),
        _ => format!("radius of {who}"),
    });
    out.replace("TARGET_SELF", "it")
        .replace("TARGET_ENE_0", "you")
}

/// The weight an act is given, or what is done to the one it has: "+10".
pub fn weight(act: u32, value: &str) -> String {
    let own = value.split_once(&format!("[{act}] "));
    let own = own.filter(|(table, _)| table.chars().all(|c| c.is_alphanumeric() || c == '_'));
    match own.and_then(|(_, change)| change.split_once(' ')) {
        Some((sign @ ("+" | "-"), by)) => format!("{sign}{}", plain(by)),
        Some(("*", by)) => format!("×{}", plain(by)),
        Some(("/", by)) => format!("÷{}", plain(by)),
        _ => plain(value),
    }
}

/// The opposite, as a condition of its own where there is one.
fn opposite(condition: &Condition) -> Option<Condition> {
    use Condition::*;
    let turned = |parts: &[Condition]| {
        let part = |part: &Condition| match part {
            Not(inner) => (**inner).clone(),
            part => opposite(part).unwrap_or_else(|| Not(Box::new(part.clone()))),
        };
        parts.iter().map(part).collect()
    };
    let mut turn = condition.clone();
    match &mut turn {
        All(parts) => return Some(Any(turned(parts))),
        Any(parts) => return Some(All(turned(parts))),
        Not(inner) => return Some((**inner).clone()),
        Distance { op, .. }
        | HpShare { op, .. }
        | Cooldown { op, .. }
        | Counter { op, .. }
        | EventRequest { op, .. } => *op = flipped(op)?.to_owned(),
        Random { op, percent, .. } => {
            *op = flipped(op)?.to_owned();
            *percent = 100. - *percent;
        }
        _ => return None,
    }
    Some(turn)
}

/// What has to be true together, or any of it, with both ends of one roll as
/// one: more than 20 and less than 50 of 100 is a chance of 30 %.
fn joined(parts: &[Condition], all: bool) -> Vec<Condition> {
    use Condition::*;
    let mut out: Vec<Condition> = Vec::new();
    for part in parts {
        let nested = match part {
            All(parts) if all => joined(parts, all),
            Any(parts) if !all => joined(parts, all),
            part => vec![part.clone()],
        };
        for part in nested {
            let Random {
                roll, op, percent, ..
            } = &part
            else {
                out.push(part);
                continue;
            };
            // An end below for one above, or the other way around.
            let other = match op.get(..1) {
                Some("<") => ">",
                Some(">") => "<",
                _ => "none",
            };
            let end = |known: &&mut Condition| {
                matches!(known, Random { roll: known, op, .. }
                    if known == roll && op.starts_with(other))
            };
            match out.iter_mut().find(end) {
                Some(Random {
                    op, percent: known, ..
                }) => {
                    let both = *known + percent;
                    *known = match all {
                        true => (both - 100.).max(0.),
                        false => both.min(100.),
                    };
                    *op = "in".into();
                }
                _ => out.push(part),
            }
        }
    }
    out
}

/// One fact per line, as charts of the bosses' moves are usually written:
/// "Max distance: 5", "Angle start: 0", "Angle width: 120". `OR` stands on a
/// line of its own.
pub fn lines(condition: &Condition) -> Vec<String> {
    use Condition::*;
    // Whose it is, unless it is the enemy's.
    let of = |who: &str| match who {
        "TARGET_SELF" => String::new(),
        "TARGET_ENE_0" => "Player ".to_owned(),
        other => format!("{other} "),
    };
    let capital = |text: String| {
        let mut chars = text.chars();
        let first = chars.next().map(|first| first.to_uppercase().to_string());
        first.unwrap_or_default() + chars.as_str()
    };
    let meters = |value: &str| plain(value).replace("its radius", "radius");
    let line = match condition {
        All(parts) => {
            // An OR among others stays on one line, so that it is clear what
            // it is about.
            let part = |part: &Condition| match part {
                Any(_) => vec![inline(part)],
                part => lines(part),
            };
            return joined(parts, true).iter().flat_map(part).collect();
        }
        Any(parts) => {
            let parts = joined(parts, false);
            let parts: Vec<Vec<String>> = parts.iter().map(lines).collect();
            return parts.join(&"OR".to_owned());
        }
        Not(inner) => {
            if let Some(turned) = opposite(inner) {
                return lines(&turned);
            }
            match &**inner {
                HasEffect { who, id } => format!("{}No special effect {id}", of(who)),
                Space { who, dir, distance } => {
                    capital(format!("{}no room {}: {distance}", of(who), side(dir)))
                }
                Other(text) => asked(text, true),
                inner => format!("Not: {}", inline(inner)),
            }
        }
        Distance { who, op, value } => {
            let who = match who.as_str() {
                "TARGET_ENE_0" => String::new(),
                other => format!("{other} "),
            };
            match op.as_str() {
                "<" | "<=" => capital(format!("{who}max distance: {}", meters(value))),
                ">" | ">=" => capital(format!("{who}min distance: {}", meters(value))),
                op => capital(format!("{who}distance {} {}", sign(op), meters(value))),
            }
        }
        Angle {
            who,
            target,
            dir,
            width,
            start,
            min,
            max,
            ..
        } => {
            let mut out = Vec::new();
            match (who.as_str(), target.as_str()) {
                ("TARGET_SELF", "TARGET_ENE_0") => {}
                ("TARGET_ENE_0", "TARGET_SELF") => out.push("Seen from the player".into()),
                _ => out.push(format!("From {who} to {target}")),
            }
            let far = |min: &&str| min.parse::<f64>().map_or(true, |min| min > 0.);
            let near = |max: &&str| max.parse::<f64>().map_or(true, |max| max < 99.);
            let (min, max) = (min.as_deref(), max.as_deref());
            let min = min
                .filter(far)
                .map(|min| format!("Min distance: {}", meters(min)));
            let max = max
                .filter(near)
                .map(|max| format!("Max distance: {}", meters(max)));
            out.extend(min.into_iter().chain(max));
            let around = width.parse::<f64>().is_ok_and(|width| width >= 360.);
            if !around || out.is_empty() {
                out.push(match start {
                    Some(start) => format!("Angle start: {start}"),
                    None => format!("Angle: {}", plain(dir)),
                });
                out.push(format!("Angle width: {}", plain(width)));
            }
            return out;
        }
        HpShare { who, op, value } => format!("{}HP {} {}", of(who), sign(op), share(value)),
        HasEffect { who, id } => capital(format!("{}special effect {id}", of(who))),
        Cooldown {
            animation,
            remaining: true,
            op,
            value,
        } => match (op.as_str(), value.as_str()) {
            ("<=" | "==", "0") => format!("Cooldown of {animation} over"),
            (">" | "~=", "0") => format!("Cooldown of {animation} running"),
            _ => format!("Cooldown of {animation} {} {}", sign(op), plain(value)),
        },
        Cooldown {
            animation,
            op,
            value,
            ..
        } => format!("Time since {animation} {} {}", sign(op), plain(value)),
        Counter { key, op, value } => {
            let name = memory(key);
            let kind = if name.starts_with('#') {
                "Counter "
            } else {
                ""
            };
            format!("{kind}{name} {} {}", sign(op), plain(value))
        }
        // Adding 0 makes a 0 of a -0.
        Random { percent, .. } => format!("Random: {}%", percent.round() + 0.),
        Space { who, dir, distance } => {
            capital(format!("{}room {}: {distance}", of(who), side(dir)))
        }
        EventRequest { op, value } => format!("Event request {} {value}", sign(op)),
        Interrupt(name) => format!("Interrupt: {}", name.trim_start_matches("INTERUPT_")),
        Activated(id) => format!("Special effect {id} starts"),
        Other(text) => asked(text, false),
    };
    vec![line]
}

/// Lua's comparisons with the signs that the other lines have.
fn compared(text: &str) -> String {
    let text = text.replace("<=", "≤").replace(">=", "≥");
    let text = text.replace("~=", "≠").replace("==", "=");
    match text.strip_prefix("timer") {
        Some(rest) => format!("Timer{rest}"),
        None => text,
    }
}

/// All of a condition in one line.
pub fn inline(condition: &Condition) -> String {
    let mut out = String::new();
    let mut after = "";
    for line in lines(condition) {
        if line == "OR" {
            after = " OR ";
            continue;
        }
        out.push_str(after);
        out.push_str(&line);
        after = ", ";
    }
    out
}

/// A step in words, for one that has no picture.
pub fn says(step: &Step) -> String {
    let text = step.text.trim();
    match &step.action {
        Action::Pick => "Pick by weight".into(),
        action => (states::does(text))
            .or_else(|| remembers(action))
            .unwrap_or_else(|| plain(text)),
    }
}

/// What a step keeps in mind: "Set counter #5 to 0".
fn remembers(action: &Action) -> Option<String> {
    let (name, key, value, unit) = match action {
        Action::SetCounter { key, value } => {
            let name = memory(key);
            let kind = if name.starts_with('#') {
                "counter "
            } else {
                ""
            };
            (format!("{kind}{name}"), name, value, "")
        }
        Action::SetTimer { key, value } => (
            format!("timer #{key}"),
            format!("timer #{key}"),
            value,
            " s",
        ),
        _ => return None,
    };
    let value = plain(value);
    let by = |sign: &str| {
        value
            .strip_prefix(&key)?
            .strip_prefix(sign)
            .map(str::to_owned)
    };
    Some(match (by(" + "), by(" - ")) {
        (Some(by), _) => format!("Increase {name} by {by}{unit}"),
        (_, Some(by)) => format!("Decrease {name} by {by}{unit}"),
        _ => format!("Set {name} to {value}{unit}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::Id;

    fn page(exits: Vec<Exit>) -> Page {
        let blocks = exits.into_iter().enumerate().map(|(id, exit)| {
            let steps = vec![Step {
                text: format!("Act{id}"),
                action: Action::Act(id as u32),
            }];
            let block = Block {
                id: Id { page: 0, block: id },
                start: id,
                end: id + 1,
                steps,
                exit,
            };
            (id, block)
        });
        Page {
            function: "Goal.Activate".into(),
            line: 0,
            entry: 0,
            blocks: blocks.collect(),
        }
    }

    fn ask(yes: usize, no: usize) -> Exit {
        Exit::Branch {
            condition: Condition::Other(String::new()),
            yes,
            no,
            tests: vec![],
        }
    }

    #[test]
    fn both_ends_of_a_roll_are_one_chance() {
        let roll = |roll: &str, op: &str, percent| Condition::Random {
            roll: roll.into(),
            op: op.into(),
            value: String::new(),
            percent,
        };
        let from_20_to_50 = Condition::All(vec![
            Condition::All(vec![Condition::Interrupt("X".into()), roll("a", ">", 80.)]),
            roll("a", "<=", 50.),
        ]);
        assert_eq!(lines(&from_20_to_50), ["Interrupt: X", "Random: 30%"]);
        let not = Condition::Not(Box::new(from_20_to_50));
        assert_eq!(lines(&not), ["Not: Interrupt: X", "OR", "Random: 70%"]);
        let two = Condition::All(vec![roll("a", ">", 80.), roll("b", "<=", 50.)]);
        assert_eq!(lines(&two), ["Random: 80%", "Random: 50%"]);
    }

    #[test]
    fn a_weight_that_changes_says_by_how_much() {
        assert_eq!(weight(7, "R3[7] + 10"), "+10");
        assert_eq!(weight(7, "actPerArr[7] * 0.5"), "×0.5");
        assert_eq!(weight(7, "25"), "25");
        // Another act's.
        assert_eq!(weight(7, "R3[17] + 10"), "R3[17] + 10");
    }

    /// `0 ?1{2} [3] .` for reading in a test.
    fn text(items: &[Item]) -> String {
        let item = |item: &Item| match item {
            Item::Do { block, .. } => block.to_string(),
            Item::Ask { yes, no, .. } => format!("?({} | {})", text(yes), text(no)),
            Item::Jump { to } => format!(">{to}"),
            Item::End => ".".into(),
            Item::State { state, .. } => format!("#{state}"),
            Item::Go { state, .. } => format!("->{state}"),
        };
        items.iter().map(item).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn no_weight_is_only_worth_a_line_after_some() {
        let mut page = page(vec![Exit::Goto(1), Exit::Return]);
        let weight = |act, value: &str| Step {
            text: String::new(),
            action: Action::Weight {
                act,
                value: value.into(),
            },
        };
        let blocks = &mut page.blocks;
        blocks.get_mut(&0).unwrap().steps = vec![weight(1, "0"), weight(2, "30")];
        blocks.get_mut(&1).unwrap().steps = vec![weight(1, "0"), weight(2, "0")];
        let steps = |block, index| Item::Do {
            block,
            steps: vec![index],
        };
        assert_eq!(outline(&page), [steps(0, 1), steps(1, 1), Item::End]);
    }

    #[test]
    fn a_chain_of_questions_meets_once_below() {
        use Exit::{Goto, Return};
        let chain = page(vec![
            ask(1, 2),
            Goto(5),
            ask(3, 4),
            Goto(5),
            Goto(5),
            Return,
        ]);
        assert_eq!(text(&outline(&chain)), "0 ?(1 | 2 ?(3 | 4)) 5 .");
    }

    #[test]
    fn an_answer_that_returns_leaves_the_rest_to_the_other() {
        use Exit::{Goto, Return};
        let guard = page(vec![ask(1, 2), Return, ask(3, 4), Goto(4), Return]);
        assert_eq!(text(&outline(&guard)), "0 ?(1 . | 2 ?(3 | ) 4 .)");
        let Item::Ask { yes, no, .. } = &outline(&guard)[1] else {
            panic!("a question");
        };
        assert!(ends(yes) && ends(no));
    }

    #[test]
    fn a_return_inside_an_answer_does_not_repeat_what_follows() {
        use Exit::{Goto, Return};
        let page = page(vec![ask(1, 4), ask(2, 3), Return, Goto(4), Return]);
        assert_eq!(text(&outline(&page)), "0 ?(1 ?(2 . | 3) | ) 4 .");
    }

    #[test]
    fn a_loop_ends_where_it_goes_back() {
        let page = page(vec![Exit::Goto(1), ask(2, 3), Exit::Goto(1), Exit::Return]);
        assert_eq!(text(&outline(&page)), "0 1 ?(2 >1 | 3 .)");
    }

    #[test]
    fn values_lose_what_only_lua_needs() {
        assert_eq!(plain("arg1:GetNumber(7) + 1"), "#7 + 1");
        let odds = r#"arg1:GetStringIndexedNumber("Run_Odds") - arg1:GetTimer(0)"#;
        assert_eq!(plain(odds), "Run_Odds - timer #0");
        // Nothing that has more to it is cut.
        assert_eq!(
            plain("GetNumber(f(1)) - GetNumber("),
            "GetNumber(f(1)) - GetNumber("
        );
    }

    #[test]
    fn conditions_are_one_fact_per_line() {
        use Condition::*;
        let near = Angle {
            who: "TARGET_SELF".into(),
            target: "TARGET_ENE_0".into(),
            dir: "AI_DIR_TYPE_F".into(),
            width: "120".into(),
            start: Some(0),
            extra: Some("-1".into()),
            min: None,
            max: Some("5.5 + arg1:GetMapHitRadius(TARGET_SELF)".into()),
        };
        let hurt = HpShare {
            who: "TARGET_SELF".into(),
            op: "<=".into(),
            value: "0.8".into(),
        };
        let form = Not(Box::new(HasEffect {
            who: "TARGET_SELF".into(),
            id: 16200,
        }));
        let roll = Random {
            roll: "R7".into(),
            op: "<".into(),
            value: "30".into(),
            percent: 29.,
        };
        assert_eq!(
            lines(&All(vec![near.clone(), roll.clone()])),
            [
                "Max distance: 5.5 + radius",
                "Angle start: 0",
                "Angle width: 120",
                "Random: 29%"
            ]
        );
        let either = Any(vec![hurt.clone(), form.clone()]);
        assert_eq!(
            lines(&either),
            ["HP ≤ 80%", "OR", "No special effect 16200"]
        );
        assert_eq!(
            lines(&All(vec![either.clone(), roll.clone()])),
            ["HP ≤ 80% OR No special effect 16200", "Random: 29%"]
        );
        // Turned around instead of a "not" before all of it.
        assert_eq!(
            lines(&Not(Box::new(All(vec![hurt, form, roll])))),
            [
                "HP > 80%",
                "OR",
                "Special effect 16200",
                "OR",
                "Random: 71%"
            ]
        );
        assert_eq!(
            inline(&Not(Box::new(near))),
            "Not: Max distance: 5.5 + radius, Angle start: 0, Angle width: 120"
        );
        assert_eq!(
            lines(&Other("arg1:GetTimer(0) <= 0".into())),
            ["Timer #0 over"]
        );
    }

    #[test]
    fn what_it_keeps_in_mind_is_set_or_counted() {
        let count = |key: &str, value: &str| {
            let (key, value) = (key.to_owned(), value.to_owned());
            remembers(&Action::SetCounter { key, value }).unwrap()
        };
        assert_eq!(
            count("5", "arg1:GetNumber(5) + 1"),
            "Increase counter #5 by 1"
        );
        assert_eq!(
            count("5", "arg1:GetNumber(6) + 1"),
            "Set counter #5 to #6 + 1"
        );
        assert_eq!(count("\"Run_Odds\"", "100"), "Set Run_Odds to 100");
        let timer = Action::SetTimer {
            key: "0".into(),
            value: "12".into(),
        };
        assert_eq!(remembers(&timer).unwrap(), "Set timer #0 to 12 s");
    }
}
