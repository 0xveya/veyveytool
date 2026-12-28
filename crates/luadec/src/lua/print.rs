//! The text of a syntax tree.
use super::marks::{self, Facts, Kind, Mark, Role};
use super::names::is_name;
use super::{Binary, Block, Call, Expr, Field, Function, Script, Stat, StatKind, Unary};
use rustc_hash::FxHashMap;
use std::fmt::Write as _;
use std::ops::Range;

/// Lua, and what its parts stand for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    pub text: String,
    /// In the order of the text; none is inside another.
    pub marks: Vec<Mark>,
    pub lines: Vec<Line>,
}

/// One line and where it comes from.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Its bytes in the text, without the line break.
    pub span: Range<usize>,
    /// The function it belongs to, as an index into the script.
    pub function: usize,
    /// The instructions behind it, none for `else` and `end`. See
    /// [`crate::Graph::blocks_at`].
    pub code: Range<usize>,
}

impl Text {
    /// The line that byte `at` of the text is in.
    pub fn line_at(&self, at: usize) -> usize {
        self.lines.partition_point(|line| line.span.end < at)
    }

    /// The marks on `line`.
    pub fn marks_on(&self, line: &Line) -> &[Mark] {
        let first = (self.marks).partition_point(|mark| mark.span.start < line.span.start);
        let last = (self.marks).partition_point(|mark| mark.span.start < line.span.end);
        &self.marks[first..last.max(first)]
    }
}

impl Script {
    /// The text of one function. In the chunk itself, every function stands
    /// as its first line.
    pub fn text(&self, index: usize) -> Text {
        let mut out = Text::default();
        if let Some(function) = self.functions.get(index) {
            let mut printer = Printer::new(self, index, function, &mut out);
            if function.depth == 0 {
                printer.facts = Facts::of(function);
                printer.stubs = true;
                printer.block(&function.body, 0);
            } else {
                printer.function(None, index, 0);
                printer.newline(index);
            }
        }
        out
    }

    /// The whole script, with every function where it was written.
    pub fn whole(&self) -> Text {
        let mut out = Text::default();
        if let Some(main) = self.functions.first() {
            let mut names = FxHashMap::default();
            for (index, function) in self.functions.iter().enumerate() {
                names.entry(function.name.as_str()).or_insert(index);
            }
            let mut printer = Printer::new(self, 0, main, &mut out);
            printer.names = Some(&names);
            printer.facts = Facts::of(main);
            printer.block(&main.body, 0);
        }
        out
    }
}

/// Lines are broken to stay this short, if they can be.
const WIDTH: usize = 120;
/// A list that is only a bit longer reads better in one line.
const LIST_WIDTH: usize = 140;
/// How far the rest of a broken line is moved in, past what it opens.
const HANG: usize = 8;

/// A space where a line can be broken.
#[derive(Clone, Copy)]
struct Break {
    at: usize,
    /// How loose it is: [`Self::OR`] and the others, further in the more
    /// expressions are around it.
    level: usize,
}

impl Break {
    const OR: usize = 0;
    const AND: usize = 1;
    const COMMA: usize = 2;
    const TERM: usize = 3;
    const LEVELS: usize = 4;

    fn is_logic(self) -> bool {
        self.level % Self::LEVELS <= Self::AND
    }
}

/// Which of the `breaks` inside of `line` to use, into `chosen` and in order.
/// Its first part starts `moved` to the right.
fn split(text: &str, line: Range<usize>, moved: usize, breaks: &[Break], chosen: &mut Vec<usize>) {
    let Some(loosest) = breaks.iter().map(|at| at.level).min() else {
        return;
    };
    let same = || breaks.iter().filter(|at| at.level == loosest);
    let is_logic = same().all(|at| at.is_logic());
    let width = moved + text[line.clone()].chars().count();
    if width <= if is_logic { WIDTH } else { LIST_WIDTH } {
        return;
    }
    let first = chosen.len();
    if is_logic {
        // Each condition stands on its own.
        chosen.extend(same().map(|at| at.at));
    } else {
        // Fill the line, but not by leaving most of it empty.
        let used = |at: &Break| moved + at.at - line.start;
        let filling = breaks
            .iter()
            .filter(|at| (WIDTH / 2..=WIDTH).contains(&used(at)));
        let best = filling.rev().min_by_key(|at| at.level);
        let fitting = same().take_while(|at| used(at) <= WIDTH).last();
        chosen.extend(best.or(fitting).or(same().next()).map(|at| at.at));
    }
    let parts: Vec<usize> = chosen.drain(first..).collect();
    let (mut start, mut moved, mut breaks) = (line.start, moved, breaks);
    for end in parts.into_iter().chain([line.end]) {
        let (inside, rest) = breaks.split_at(breaks.partition_point(|at| at.at < end));
        split(text, start..end, moved, inside, chosen);
        if end < line.end {
            chosen.push(end);
            breaks = &rest[1..];
        }
        (start, moved) = (end + 1, HANG);
    }
}

const UNARY: u8 = 7;
const ATOM: u8 = 9;

impl Binary {
    /// How tight it binds, on the left and on the right.
    fn binds(self) -> (u8, u8) {
        match self {
            // The same either way around.
            Self::Or => (1, 1),
            Self::And => (2, 2),
            Self::Equal
            | Self::Unequal
            | Self::Less
            | Self::LessEqual
            | Self::Greater
            // Two in a row are legal, but nobody reads them right.
            | Self::GreaterEqual => (4, 4),
            Self::Concat => (5, 4),
            Self::Add | Self::Subtract => (5, 6),
            Self::Multiply | Self::Divide => (6, 7),
            Self::Power => (9, 8),
        }
    }

    fn precedence(self) -> u8 {
        match self {
            Self::Concat => 4,
            Self::Power => 8,
            Self::Or | Self::And | Self::Add | Self::Subtract | Self::Multiply | Self::Divide => {
                self.binds().0
            }
            _ => 3,
        }
    }

    fn symbol(self) -> &'static str {
        match self {
            Self::Or => " or ",
            Self::And => " and ",
            Self::Equal => " == ",
            Self::Unequal => " ~= ",
            Self::Less => " < ",
            Self::LessEqual => " <= ",
            Self::Greater => " > ",
            Self::GreaterEqual => " >= ",
            Self::Concat => " .. ",
            Self::Add => " + ",
            Self::Subtract => " - ",
            Self::Multiply => " * ",
            Self::Divide => " / ",
            Self::Power => " ^ ",
        }
    }
}

fn precedence(expr: &Expr) -> u8 {
    match expr {
        Expr::Binary(op, _) => op.precedence(),
        Expr::Unary(..) => UNARY,
        // A minus is part of the number.
        Expr::Number(value) if value.is_sign_negative() => UNARY,
        _ => ATOM,
    }
}

struct Printer<'a> {
    script: &'a Script,
    index: usize,
    function: &'a Function,
    facts: Facts,
    names: Option<&'a FxHashMap<&'a str, usize>>,
    /// The instructions behind the line being written.
    code: Range<usize>,
    out: &'a mut Text,
    /// Write functions as their first line only.
    stubs: bool,
    /// Where the line being written can be broken.
    breaks: Vec<Break>,
    /// How many expressions are around what is being written.
    inside: usize,
}

impl<'a> Printer<'a> {
    /// Without knowing yet what the function's variables stand for.
    fn new(script: &'a Script, index: usize, function: &'a Function, out: &'a mut Text) -> Self {
        Self {
            script,
            index,
            function,
            facts: Facts::default(),
            names: None,
            code: 0..0,
            out,
            stubs: false,
            breaks: Vec::new(),
            inside: 0,
        }
    }

    fn put(&mut self, text: &str) {
        self.out.text.push_str(text);
    }

    /// End the line, which belongs to `function`.
    fn newline(&mut self, function: usize) {
        let mut start = (self.out.lines.last()).map_or(0, |line| line.span.end + 1);
        let code = std::mem::replace(&mut self.code, 0..0);
        if !self.breaks.is_empty() {
            if self.out.text.len() - start > WIDTH {
                self.break_up(&mut start, function, &code);
            }
            self.breaks.clear();
        }
        self.out.lines.push(Line {
            span: start..self.out.text.len(),
            function,
            code,
        });
        self.out.text.push('\n');
    }

    /// Break the line from `start` on if it is too long. The last part is
    /// left for the caller, starting at the new `start`.
    fn break_up(&mut self, start: &mut usize, function: usize, code: &Range<usize>) {
        let Text { text, marks, lines } = &mut *self.out;
        let line = *start..text.len();
        let marks = &mut marks[..];
        let first = marks.partition_point(|mark| mark.span.start < line.start);
        let marks = &mut marks[first..];
        // What has a meaning stays in one piece.
        self.breaks.retain(|at| {
            at.at > line.start && !(marks.iter()).any(|mark| mark.span.contains(&at.at))
        });
        let mut chosen = Vec::new();
        split(text, line.clone(), 0, &self.breaks, &mut chosen);
        if chosen.is_empty() {
            return;
        }
        let whole = text.split_off(line.start);
        let indent = whole.len() - whole.trim_start_matches(' ').len() + HANG;
        let mut from = 0;
        for at in &chosen {
            let at = at - line.start;
            text.push_str(&whole[from..at]);
            lines.push(Line {
                span: *start..text.len(),
                function,
                code: code.clone(),
            });
            text.push('\n');
            *start = text.len();
            text.extend(std::iter::repeat_n(' ', indent));
            from = at + 1;
        }
        text.push_str(&whole[from..]);
        for mark in marks {
            let moved = chosen.partition_point(|at| *at < mark.span.start) * indent;
            mark.span.start += moved;
            mark.span.end += moved;
        }
    }

    /// Between two parts of a list.
    fn comma(&mut self) {
        self.put(",");
        self.breakable(Break::COMMA);
        self.put(" ");
    }

    fn operator(&mut self, op: Binary) {
        match op {
            Binary::Or => self.breakable(Break::OR),
            Binary::And => self.breakable(Break::AND),
            Binary::Add | Binary::Concat => self.breakable(Break::TERM),
            _ => {}
        }
        self.put(op.symbol());
    }

    /// The line can be broken here, instead of the space that comes next.
    fn breakable(&mut self, kind: usize) {
        self.breaks.push(Break {
            at: self.out.text.len(),
            level: self.inside * Break::LEVELS + kind,
        });
    }

    /// Write what is inside of brackets.
    fn bracketed(&mut self, open: &str, write: impl FnOnce(&mut Self), close: &str) {
        self.put(open);
        self.inside += 1;
        write(self);
        self.inside -= 1;
        self.put(close);
    }

    /// Write something that has a meaning.
    fn marked(&mut self, kind: Option<Kind>, write: impl FnOnce(&mut Self)) {
        let start = self.out.text.len();
        write(self);
        if let Some(kind) = kind {
            let span = start..self.out.text.len();
            self.out.marks.push(Mark { span, kind });
        }
    }

    fn indent(&mut self, depth: usize) {
        const SPACES: &str = "                                        ";
        let mut left = depth * 4;
        while left > 0 {
            let now = left.min(SPACES.len());
            self.put(&SPACES[..now]);
            left -= now;
        }
    }

    fn block(&mut self, block: &Block, depth: usize) {
        for (at, stat) in block.iter().enumerate() {
            if at > 0 && self.is_apart(&block[at - 1], stat, depth) {
                self.newline(self.index);
            }
            self.indent(depth);
            self.code = stat.code.clone();
            self.stat(stat, depth);
            // A function's last line is its own.
            self.newline(match stat.kind {
                StatKind::Function { function, .. } if !self.stubs => function,
                _ => self.index,
            });
        }
    }

    /// Whether there is an empty line between these two.
    fn is_apart(&self, one: &Stat, next: &Stat, depth: usize) -> bool {
        let is_function = |stat: &Stat| matches!(stat.kind, StatKind::Function { .. });
        if !self.stubs && (is_function(one) || is_function(next)) {
            return true;
        }
        let is_local = |stat: &Stat| matches!(stat.kind, StatKind::Local { .. });
        match depth {
            // What the whole file shares.
            0 => is_local(one) != is_local(next),
            // The parts of a function, not those of a part.
            1 => matches!(
                one.kind,
                StatKind::If { .. }
                    | StatKind::While { .. }
                    | StatKind::Repeat { .. }
                    | StatKind::NumericFor { .. }
                    | StatKind::GenericFor { .. }
                    | StatKind::Do(_)
            ),
            _ => false,
        }
    }

    fn local(&mut self, local: usize) {
        let function = self.function;
        self.put(function.locals.get(local).map_or("?", |local| &local.name));
    }

    fn locals(&mut self, locals: &[usize]) {
        for (at, local) in locals.iter().enumerate() {
            if at > 0 {
                self.comma();
            }
            self.local(*local);
        }
    }

    fn stat(&mut self, stat: &Stat, depth: usize) {
        match &stat.kind {
            StatKind::Local { locals, values } => {
                self.put("local ");
                self.locals(locals);
                for (at, value) in values.iter().enumerate() {
                    if at == 0 {
                        self.put(" = ");
                    } else {
                        self.comma();
                    }
                    let role = locals.get(at).and_then(|local| self.facts.role_of(*local));
                    self.given(value, role, depth);
                }
            }
            StatKind::Assign { targets, values } => {
                self.list(targets, depth);
                self.put(" = ");
                match (targets.as_slice(), values.as_slice()) {
                    ([Expr::Local(local)], [value]) => {
                        self.given(value, self.facts.role_of(*local), depth);
                    }
                    ([Expr::Index(index)], [value]) if self.facts.is_weight_table(&index.0) => {
                        self.weight(&index.1, value, depth);
                    }
                    _ => self.list(values, depth),
                }
            }
            StatKind::Call(call) => self.expr(call, 0, depth),
            StatKind::Function { target, function } => {
                self.function(Some(target), *function, depth);
            }
            StatKind::LocalFunction { local, function } => {
                self.put("local ");
                self.function(Some(&Expr::Local(*local)), *function, depth);
            }
            StatKind::If { arms, otherwise } => {
                for (at, arm) in arms.iter().enumerate() {
                    if at > 0 {
                        self.indent(depth);
                        self.code = arm.code.clone();
                    }
                    self.put(if at > 0 { "elseif " } else { "if " });
                    self.expr(&arm.condition, 0, depth);
                    self.put(" then");
                    self.newline(self.index);
                    self.block(&arm.body, depth + 1);
                }
                if let Some(block) = otherwise {
                    self.indent(depth);
                    self.put("else");
                    self.newline(self.index);
                    self.block(block, depth + 1);
                }
                self.end(depth);
            }
            StatKind::While { condition, body } => {
                self.put("while ");
                self.expr(condition, 0, depth);
                self.put(" do");
                self.newline(self.index);
                self.block(body, depth + 1);
                self.end(depth);
            }
            StatKind::Repeat { body, until } => {
                self.put("repeat");
                let code = std::mem::replace(&mut self.code, 0..0);
                self.newline(self.index);
                self.block(body, depth + 1);
                self.indent(depth);
                self.code = code;
                self.put("until ");
                self.expr(until, 0, depth);
            }
            StatKind::NumericFor {
                local,
                start,
                limit,
                step,
                body,
            } => {
                self.put("for ");
                self.local(*local);
                self.put(" = ");
                self.expr(start, 0, depth);
                for value in [Some(limit), step.as_ref()].into_iter().flatten() {
                    self.put(", ");
                    self.expr(value, 0, depth);
                }
                self.put(" do");
                self.newline(self.index);
                self.block(body, depth + 1);
                self.end(depth);
            }
            StatKind::GenericFor {
                locals,
                values,
                body,
            } => {
                self.put("for ");
                self.locals(locals);
                self.put(" in ");
                self.list(values, depth);
                self.put(" do");
                self.newline(self.index);
                self.block(body, depth + 1);
                self.end(depth);
            }
            StatKind::Do(body) => {
                self.code = 0..0;
                self.put("do");
                self.newline(self.index);
                self.block(body, depth + 1);
                self.end(depth);
            }
            StatKind::Break => self.put("break"),
            StatKind::Unread(why) => {
                self.put("-- ");
                self.put(why);
            }
            StatKind::Return(values) => {
                self.put("return");
                if !values.is_empty() {
                    self.put(" ");
                    self.list(values, depth);
                }
            }
        }
    }

    fn end(&mut self, depth: usize) {
        self.indent(depth);
        self.put("end");
    }

    /// `function name(…) … end`. Without a `target` it has its own name.
    fn function(&mut self, target: Option<&Expr>, index: usize, depth: usize) {
        let Some(inner) = self.script.functions.get(index) else {
            return;
        };
        self.put("function ");
        match target {
            Some(target) => self.expr(target, 0, depth),
            None if !inner.name.contains('@') => {
                let act = marks::act(&inner.name).map(Kind::Act);
                self.marked(act, |out| out.put(&inner.name));
            }
            None => {}
        }
        self.anonymous(index, inner, depth);
    }

    /// The parameters and the block.
    fn anonymous(&mut self, index: usize, inner: &'a Function, depth: usize) {
        let (script, code, stubs) = (self.script, self.code.clone(), self.stubs);
        let mut printer = Printer {
            code,
            stubs,
            names: self.names,
            ..Printer::new(script, index, inner, &mut *self.out)
        };
        printer.put("(");
        for local in 0..inner.params {
            if local > 0 {
                printer.put(", ");
            }
            printer.local(local);
        }
        if inner.vararg {
            printer.put(if inner.params > 0 { ", ..." } else { "..." });
        }
        printer.put(")");
        if stubs {
            printer.put(" --[[ … ]] end");
            return;
        }
        // Its first and last line are part of it, but not of its code.
        printer.code = 0..0;
        printer.newline(index);
        printer.facts = Facts::of(inner);
        printer.block(&inner.body, depth + 1);
        printer.end(depth);
        self.code = 0..0;
    }

    /// A value for a variable, whose numbers stand for `role`.
    fn given(&mut self, value: &Expr, role: Option<Role>, depth: usize) {
        match role {
            Some(role) => self.valued(value, role, None, depth),
            None => self.expr(value, 0, depth),
        }
    }

    /// Write `expr` where numbers stand for `role`. `call` is what it is an
    /// argument of.
    fn valued(&mut self, expr: &Expr, role: Role, call: Option<&Call>, depth: usize) {
        match expr {
            Expr::Binary(op @ (Binary::And | Binary::Or), sides) => {
                // Either one may be it.
                for (at, side) in [&sides.0, &sides.1].into_iter().enumerate() {
                    if at > 0 {
                        self.operator(*op);
                    }
                    if precedence(side) < op.precedence() {
                        self.bracketed("(", |out| out.valued(side, role, call, depth), ")");
                    } else {
                        self.valued(side, role, call, depth);
                    }
                }
            }
            Expr::String(name) if role == Role::StringNumber => {
                let kind = Kind::StringNumber(name.clone());
                self.marked(Some(kind), |out| out.string(name));
            }
            _ => {
                let kind = (self.facts.number(expr)).and_then(|value| match role {
                    Role::Cooldown(at) => {
                        let animation = self.facts.number(call?.args.get(at)?)?;
                        match Role::Animation.of(animation)? {
                            Kind::Animation(animation) => Some(Kind::Cooldown {
                                animation,
                                seconds: value,
                            }),
                            _ => None,
                        }
                    }
                    role => role.of(value),
                });
                match kind {
                    // Nothing inside has a meaning of its own then.
                    Some(kind) => {
                        let inside = self.out.marks.len();
                        self.marked(Some(kind), |out| out.expr(expr, 0, depth));
                        let last = self.out.marks.len() - 1;
                        self.out.marks.drain(inside..last);
                    }
                    None => self.expr(expr, 0, depth),
                }
            }
        }
    }

    /// The weight of the act that `key` names.
    fn weight(&mut self, key: &Expr, value: &Expr, depth: usize) {
        let kind = (|| {
            let act = self.facts.number(key).filter(|act| *act >= 0.0)? as u32;
            let value = self.facts.number(value)?;
            Some(Kind::Weight { act, value })
        })();
        self.marked(kind, |out| out.expr(value, 0, depth));
    }

    /// The name of a function or anything else the whole game knows.
    fn global(&mut self, name: &super::Name) {
        let kind = if name.starts_with("GOAL_") && !name.starts_with("GOAL_RESULT_") {
            Some(Kind::Goal(name.clone()))
        } else if let Some(act) = marks::act(name) {
            Some(Kind::Act(act))
        } else if let Some(names) = self.names {
            names.get(&**name).copied().map(Kind::Function)
        } else {
            (self.script.functions.iter())
                .position(|function| function.name == **name)
                .map(Kind::Function)
        };
        self.marked(kind, |out| out.put(name));
    }

    fn list(&mut self, values: &[Expr], depth: usize) {
        for (at, value) in values.iter().enumerate() {
            if at > 0 {
                self.comma();
            }
            self.expr(value, 0, depth);
        }
    }

    /// Write `expr`, in parentheses if it binds less than `least`.
    fn expr(&mut self, expr: &Expr, least: u8, depth: usize) {
        if precedence(expr) < least {
            return self.bracketed("(", |out| out.expr(expr, 0, depth), ")");
        }
        match expr {
            Expr::Nil => self.put("nil"),
            Expr::Bool(value) => self.put(if *value { "true" } else { "false" }),
            Expr::Number(value) => self.number(*value),
            Expr::String(text) => self.string(text),
            Expr::Local(local) => self.local(*local),
            Expr::Upvalue(index) => {
                let function = self.function;
                self.put(function.upvalues.get(*index).map_or("?", |name| name));
            }
            Expr::Global(name) => self.global(name),
            Expr::Index(index) => {
                self.object(&index.0, depth);
                match &index.1 {
                    Expr::String(name) if is_name(name) => {
                        self.put(".");
                        self.put(name);
                    }
                    key => {
                        let act = (self.facts.is_act_table(&index.0))
                            .then(|| self.facts.number(key))
                            .flatten()
                            .filter(|act| *act >= 0.0)
                            .map(|act| Kind::Act(act as u32));
                        let key = |out: &mut Self| out.marked(act, |out| out.expr(key, 0, depth));
                        self.bracketed("[", key, "]");
                    }
                }
            }
            Expr::Call(call) => self.call(call, depth),
            Expr::Paren(value) => {
                self.bracketed("(", |out| out.expr(value, 0, depth), ")");
            }
            Expr::Function(index) => {
                if let Some(inner) = self.script.functions.get(*index) {
                    self.put("function");
                    self.anonymous(*index, inner, depth);
                }
            }
            Expr::Table(fields) => {
                self.bracketed("{", |out| out.fields(fields, depth), "}");
            }
            Expr::Unary(op, value) => {
                self.put(match op {
                    Unary::Minus => "-",
                    Unary::Not => "not ",
                });
                // Two minuses would start a comment.
                let least = if precedence(value) == UNARY && *op == Unary::Minus {
                    ATOM
                } else {
                    UNARY
                };
                self.expr(value, least, depth);
            }
            Expr::Binary(op, sides) => {
                let (left, right) = op.binds();
                let compared = matches!(op, Binary::Equal | Binary::Unequal);
                let effect = |out: &mut Self, value: &Expr, other: &Expr, least| {
                    if compared && precedence(value) >= least && out.facts.is_active_effect(other) {
                        out.valued(value, Role::SpEffect, None, depth);
                    } else {
                        out.expr(value, least, depth);
                    }
                };
                effect(self, &sides.0, &sides.1, left);
                self.operator(*op);
                effect(self, &sides.1, &sides.0, right);
            }
        }
    }

    fn fields(&mut self, fields: &[Field], depth: usize) {
        for (at, field) in fields.iter().enumerate() {
            if at > 0 {
                self.comma();
            }
            match field {
                Field::Item(value) => self.expr(value, 0, depth),
                Field::Keyed(key, value) => {
                    match key {
                        Expr::String(name) if is_name(name) => self.put(name),
                        key => self.bracketed("[", |out| out.expr(key, 0, depth), "]"),
                    }
                    self.put(" = ");
                    self.expr(value, 0, depth);
                }
            }
        }
    }

    /// What is called or indexed: only some expressions can be without
    /// parentheses.
    fn object(&mut self, expr: &Expr, depth: usize) {
        let plain = matches!(
            expr,
            Expr::Local(_)
                | Expr::Upvalue(_)
                | Expr::Global(_)
                | Expr::Index(_)
                | Expr::Call(_)
                | Expr::Paren(_)
        );
        self.expr(expr, if plain { 0 } else { ATOM + 1 }, depth);
    }

    fn call(&mut self, call: &Call, depth: usize) {
        self.object(&call.callee, depth);
        if let Some(method) = &call.method {
            self.put(":");
            self.put(method);
        }
        self.bracketed("(", |out| out.arguments(call, depth), ")");
    }

    fn arguments(&mut self, call: &Call, depth: usize) {
        for (at, arg) in call.args.iter().enumerate() {
            if at > 0 {
                self.comma();
            }
            match marks::role(call, at) {
                Some(role) => self.valued(arg, role, Some(call), depth),
                None => self.expr(arg, 0, depth),
            }
        }
    }

    fn number(&mut self, value: f64) {
        let out = &mut self.out.text;
        // Most are small and whole. A zero may have a sign, though.
        if value == value.trunc() && (1.0..1e5).contains(&value) {
            let (mut rest, mut from) = (value as u32, 5);
            let mut digits = [0; 5];
            while rest > 0 {
                from -= 1;
                digits[from] = b'0' + (rest % 10) as u8;
                rest /= 10;
            }
            out.extend(digits[from..].iter().map(|digit| char::from(*digit)));
            return;
        }
        _ = if value == 0.0 && value.is_sign_negative() {
            write!(out, "-0")
        } else if value.fract() == 0.0 && value.abs() < 1e15 {
            write!(out, "{}", value as i64)
        } else if value.is_finite() {
            write!(out, "{value}")
        } else {
            // Only a sum too large to write.
            write!(out, "{}1e999", if value < 0.0 { "-" } else { "" })
        };
    }

    fn string(&mut self, text: &str) {
        let out = &mut self.out.text;
        out.push('"');
        for char in text.chars() {
            match char {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                char if char.is_ascii_control() => _ = write!(out, "\\{:03}", char as u32),
                char => out.push(char),
            }
        }
        out.push('"');
    }
}
