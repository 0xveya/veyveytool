//! The code as text, with what its numbers stand for.
use crate::expr::{COUNTER, Expr, ROLL, TIMER, query};
use crate::machine::{ATTACK, Action, slot};
use crate::params::{Role, argument};
use crate::structure::{Arm, Block, During, Kind, Stat};
use crate::{Code, Function, is_mode};
use std::fmt::Write as _;
use std::ops::Range;
use veyveytool_esd::Binary;
use veyveytool_fight::human::esd_group;
use veyveytool_fight::outline::command_name;
use veyveytool_luadec::lua::{Kind as Means, Line, Mark, Text};
use veyveytool_statefight::number;

/// Text for whoever made the game, with what it says.
const MESSAGES: [i32; 4] = [90, 91, 92, 93];

/// What a group is called in the code.
pub fn group_name(group: i64) -> String {
    match is_mode(group) {
        true => format!("Mode{group}"),
        false => match esd_group(&group.to_string()) {
            name if name.starts_with('x') => name,
            name => format!("x{name}"),
        },
    }
}

impl Code {
    /// The text of every function, with a line between them.
    pub fn whole(&self) -> Text {
        let mut out = Text::default();
        for index in 0..self.functions.len() {
            let from = out.text.len();
            let part = self.text(index);
            out.text.push_str(&part.text);
            let moved = |span: Range<usize>| span.start + from..span.end + from;
            out.lines.extend(part.lines.into_iter().map(|line| Line {
                span: moved(line.span),
                ..line
            }));
            out.marks.extend(part.marks.into_iter().map(|mark| Mark {
                span: moved(mark.span),
                ..mark
            }));
            if index + 1 < self.functions.len() {
                let end = out.text.len();
                out.lines.push(Line {
                    span: end..end,
                    function: index,
                    code: 0..0,
                });
                out.text.push('\n');
            }
        }
        out
    }

    /// The text of one function.
    pub fn text(&self, index: usize) -> Text {
        let mut out = Text::default();
        if let Some(function) = self.functions.get(index) {
            let mut printer = Printer {
                code: self,
                function,
                index,
                out: &mut out,
                start: 0,
            };
            printer.function();
        }
        out
    }
}

struct Printer<'a> {
    code: &'a Code,
    function: &'a Function,
    index: usize,
    out: &'a mut Text,
    /// Where the line begins.
    start: usize,
}

/// How tight what stands around a value binds.
const OR: u8 = 1;
const AND: u8 = 2;
const COMPARE: u8 = 3;
const ADD: u8 = 5;
const MULTIPLY: u8 = 6;
const UNARY: u8 = 7;

fn binds(op: Binary) -> (u8, &'static str) {
    match op {
        Binary::Or => (OR, " or "),
        Binary::And => (AND, " and "),
        Binary::AtMost => (COMPARE, " <= "),
        Binary::AtLeast => (COMPARE, " >= "),
        Binary::Less => (COMPARE, " < "),
        Binary::Greater => (COMPARE, " > "),
        Binary::Equal => (COMPARE, " == "),
        Binary::NotEqual => (COMPARE, " ~= "),
        Binary::Add => (ADD, " + "),
        Binary::Subtract => (ADD, " - "),
        Binary::Multiply => (MULTIPLY, " * "),
        Binary::Divide => (MULTIPLY, " / "),
    }
}

/// As short as the game has it: 0.8, not 0.800000011920929.
fn number_text(number: f64) -> String {
    match number.fract() == 0. {
        true => format!("{}", number as i64),
        false => format!("{}", number as f32),
    }
}

impl Printer<'_> {
    fn push(&mut self, text: &str) {
        self.out.text.push_str(text);
    }

    fn indent(&mut self, depth: usize) {
        self.start = self.out.text.len();
        for _ in 0..depth {
            self.push("    ");
        }
    }

    /// Ends the line, which is from `state` if it says what that does.
    fn end(&mut self, state: Option<i64>) {
        let state = state.and_then(|state| usize::try_from(state).ok());
        self.out.lines.push(Line {
            span: self.start..self.out.text.len(),
            function: self.index,
            code: state.map_or(0..0, |state| state..state + 1),
        });
        self.push("\n");
    }

    fn line(&mut self, depth: usize, state: Option<i64>, text: &str) {
        self.indent(depth);
        self.push(text);
        self.end(state);
    }

    fn function(&mut self) {
        let name = group_name(self.function.group);
        let params = self.function.params.join(", ");
        self.line(0, None, &format!("function {name}({params})"));
        self.block(&self.function.body, 1);
        self.line(0, None, "end");
    }

    fn mark(&mut self, span: Range<usize>, kind: Means) {
        self.out.marks.push(Mark { span, kind });
    }

    fn block(&mut self, block: &Block, depth: usize) {
        for stat in block {
            self.stat(stat, depth);
        }
    }

    /// `if`, each `elseif` and `else`.
    fn choice(&mut self, state: i64, arms: &[Arm], otherwise: &Block, depth: usize) {
        for (index, arm) in arms.iter().enumerate() {
            self.indent(depth);
            self.push(if index == 0 { "if " } else { "elseif " });
            self.expr(&arm.when, 0);
            self.push(" then");
            self.end(Some(arm.state));
            self.block(&arm.body, depth + 1);
        }
        if !otherwise.is_empty() {
            self.line(depth, Some(state), "else");
            self.block(otherwise, depth + 1);
        }
        self.line(depth, None, "end");
    }

    /// Waits for `when`, or for any arm of the `if` below.
    fn wait(&mut self, state: i64, during: &During, when: Option<&Expr>, depth: usize) {
        if !during.is_empty() {
            self.line(depth, Some(state), "repeat");
            self.actions(state, during, depth + 1);
        }
        self.indent(depth);
        self.push(if during.is_empty() {
            "WaitUntil("
        } else {
            "until "
        });
        match when {
            Some(when) => self.expr(when, 0),
            None => self.push("any"),
        }
        if during.is_empty() {
            self.push(")");
        }
        if when.is_none() {
            self.push(" -- of these");
        }
        self.end(Some(state));
    }

    fn actions(&mut self, state: i64, actions: &[Action], depth: usize) {
        for action in actions {
            self.action(state, action, depth);
        }
    }

    fn stat(&mut self, stat: &Stat, depth: usize) {
        let state = stat.state;
        let here = Some(state);
        match &stat.kind {
            Kind::Do(action) => self.action(state, action, depth),
            Kind::Call {
                group,
                args,
                result,
            } => {
                self.indent(depth);
                if *result {
                    self.push("local result = ");
                }
                self.push(&group_name(*group));
                self.push("(");
                self.group_args(*group, args);
                self.push(")");
                self.end(here);
            }
            Kind::Start { group, args } => {
                self.indent(depth);
                self.push("Start(");
                self.push(&group_name(*group));
                if !args.is_empty() {
                    self.push(", ");
                }
                self.group_args(*group, args);
                self.push(")");
                self.end(here);
            }
            Kind::If {
                waits,
                arms,
                otherwise,
            } => {
                if let Some(during) = waits {
                    self.wait(state, during, None, depth);
                }
                self.choice(state, arms, otherwise, depth);
            }
            Kind::Until { during, when } => self.wait(state, during, Some(when), depth),
            Kind::Forever(during) if during.is_empty() => {
                self.line(depth, here, "WaitForever()");
            }
            Kind::Forever(during) => {
                self.line(depth, here, "while true do");
                self.actions(state, during, depth + 1);
                self.line(depth, None, "end");
            }
            Kind::While { when, body } => {
                self.indent(depth);
                self.push("while ");
                match when.is_always() {
                    true => self.push("true"),
                    false => self.expr(when, 0),
                }
                self.push(" do");
                self.end(here);
                self.block(body, depth + 1);
                self.line(depth, None, "end");
            }
            Kind::Repeat { body, until } => {
                self.line(depth, here, "repeat");
                self.block(body, depth + 1);
                self.indent(depth);
                self.push("until ");
                self.expr(until, 0);
                self.end(here);
            }
            Kind::Break => self.line(depth, here, "break"),
            Kind::Goto(to) => self.line(depth, here, &format!("goto state{to}")),
            Kind::Label(id) => self.line(depth, here, &format!("::state{id}::")),
            Kind::Return(None) => self.line(depth, here, "return"),
            Kind::Return(Some(value)) => {
                self.indent(depth);
                self.push("return ");
                self.expr(value, 0);
                self.end(here);
            }
        }
    }

    fn action(&mut self, state: i64, action: &Action, depth: usize) {
        if let Action::When(when, action) = action {
            self.indent(depth);
            self.push("if ");
            self.expr(when, 0);
            self.push(" then");
            self.end(Some(state));
            self.action(state, action, depth + 1);
            self.line(depth, None, "end");
            return;
        }
        self.indent(depth);
        match action {
            Action::Roll { slot, from, to } => {
                // `roll1 = …`, or by a number that isn't known here.
                match self::slot(ROLL, slot) {
                    Some(name) => {
                        self.push(&name);
                        self.push(" = ");
                        match from == to {
                            true => self.expr(from, 0),
                            false => self.call("Random", &[from, to]),
                        }
                    }
                    None => self.call("SetRandom", &[slot, from, to]),
                }
            }
            Action::Timer(slot) => match self::slot(TIMER, slot) {
                Some(name) => self.push(&format!("{name} = 0")),
                None => self.call("StartTimer", &[slot]),
            },
            Action::Counter { slot, value } => match self::slot(COUNTER, slot) {
                Some(name) => {
                    self.push(&name);
                    self.push(" = ");
                    self.expr(value, 0);
                }
                None => self.call("SetCounter", &[slot, value]),
            },
            Action::Command { id, args } => self.command(*id, args),
            Action::Run { group, args } => {
                self.push(&group_name(*group));
                self.push("(");
                self.group_args(*group, args);
                self.push(")");
            }
            Action::Return(value) => {
                self.push("return ");
                self.expr(value, 0);
            }
            Action::When(..) => unreachable!("handled above"),
        }
        self.end(Some(state));
    }

    fn command(&mut self, id: i32, args: &[Expr]) {
        if MESSAGES.contains(&id)
            && let Some(Expr::Text(text)) = args.iter().find(|arg| matches!(arg, Expr::Text(_)))
        {
            let text = text.trim_matches('"').replace(['\r', '\n'], " ");
            self.push(&format!("-- {text}"));
            return;
        }
        let known = u32::try_from(id).ok().and_then(command_name);
        let name = match id {
            ATTACK => "Attack".to_owned(),
            5301 => "SetMode".to_owned(),
            _ => known.unwrap_or_else(|| format!("cmd{id}")),
        };
        self.push(&name);
        self.push("(");
        for (index, arg) in args.iter().enumerate() {
            if index > 0 {
                self.push(", ");
            }
            self.with_role(arg, (id == ATTACK && index == 0).then_some(Role::Attack));
        }
        self.push(")");
    }

    fn call(&mut self, name: &str, args: &[&Expr]) {
        self.push(name);
        self.push("(");
        for (index, arg) in args.iter().enumerate() {
            if index > 0 {
                self.push(", ");
            }
            self.expr(arg, 0);
        }
        self.push(")");
    }

    fn group_args(&mut self, group: i64, args: &[Expr]) {
        let code = self.code;
        let roles = code.roles.get(&group);
        for (index, arg) in args.iter().enumerate() {
            if index > 0 {
                self.push(", ");
            }
            self.with_role(arg, roles.and_then(|roles| roles.get(&index)).copied());
        }
    }

    /// A value that is an attack says so.
    fn with_role(&mut self, value: &Expr, role: Option<Role>) {
        let from = self.out.text.len();
        self.expr(value, 0);
        if role == Some(Role::Attack)
            && let Some(id) = value.number().filter(|id| (0. ..100.).contains(id))
            && let Some(act) = number(id as u32)
        {
            self.mark(from..self.out.text.len(), Means::Act(act));
        }
    }

    /// `value` inside of something that binds this tight.
    fn expr(&mut self, value: &Expr, around: u8) {
        match value {
            Expr::Number(number) => {
                let text = number_text(*number);
                self.push(&text);
            }
            Expr::Text(text) => {
                let text = text.replace(['\r', '\n'], " ");
                self.push(&text);
            }
            Expr::Query(id @ (ROLL | TIMER | COUNTER), args) if args.len() == 1 => {
                match slot(*id, &args[0]) {
                    Some(name) => self.push(&name),
                    None => {
                        let name = match *id {
                            ROLL => "Roll",
                            TIMER => "Timer",
                            _ => "Counter",
                        };
                        self.call(name, &[&args[0]]);
                    }
                }
            }
            Expr::Query(id, args) => {
                let args: Vec<&Expr> = args.iter().collect();
                self.call(&query(*id), &args);
            }
            Expr::Argument(index) => {
                let known = argument(value).and_then(|at| self.function.params.get(at));
                match known.cloned() {
                    Some(name) => self.push(&name),
                    None => self.call("Argument", &[index]),
                }
            }
            Expr::Result => self.push("result"),
            Expr::Finished => self.push("Finished()"),
            Expr::Returned(value) => self.call("Returned", &[value]),
            Expr::Kept(register) => {
                let _ = write!(self.out.text, "r{register}");
            }
            Expr::Negate(value) => {
                self.push("-");
                self.expr(value, UNARY);
            }
            Expr::Not(value) => {
                self.push("not ");
                self.expr(value, UNARY);
            }
            Expr::All(parts) => self.joined(parts, Binary::And, around),
            Expr::Any(parts) => self.joined(parts, Binary::Or, around),
            Expr::Binary(op, sides) => {
                let (tight, sign) = binds(*op);
                let wraps = tight < around || (tight == COMPARE && around == COMPARE);
                self.wrapped(wraps, |printer| {
                    printer.expr(&sides.0, tight);
                    printer.push(sign);
                    // `a - (b - c)`
                    let right = tight + u8::from(matches!(op, Binary::Subtract | Binary::Divide));
                    printer.expr(&sides.1, right);
                });
            }
        }
    }

    fn wrapped(&mut self, wraps: bool, write: impl FnOnce(&mut Self)) {
        if wraps {
            self.push("(");
        }
        write(self);
        if wraps {
            self.push(")");
        }
    }

    fn joined(&mut self, parts: &[Expr], op: Binary, around: u8) {
        let (tight, sign) = binds(op);
        self.wrapped(tight < around, |printer| {
            for (index, part) in parts.iter().enumerate() {
                if index > 0 {
                    printer.push(sign);
                }
                printer.expr(part, tight);
            }
        });
    }
}
