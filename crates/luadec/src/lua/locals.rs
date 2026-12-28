//! Names for the variables a compiled script has none for anymore. They come
//! from the script itself: from the call that fills a variable, such as
//! `distance` from `ai:GetDist(…)`, or from the argument it is given as.
use super::names;
use super::{Arm, Binary, Block, Call, Expr, Field, Function, Name, Stat, StatKind};
use rustc_hash::{FxHashMap, FxHashSet};
use std::borrow::Cow;
use std::sync::Arc;

/// What argument `index` of `call` is.
fn argument(call: &Call, index: usize) -> Option<&'static str> {
    let names = match (&call.method, &call.callee) {
        (Some(method), _) => {
            let adds = ["AddSubGoal", "AddTopGoal", "AddSubGoal_Front"];
            let (true, Some(Expr::Global(goal))) = (adds.contains(&&**method), call.args.first())
            else {
                return None;
            };
            return names::goal(goal).get(index.checked_sub(1)?).copied();
        }
        (None, Expr::Global(function)) => names::shared(function),
        _ => return None,
    };
    names.get(index).copied()
}

/// What `method` is called on: the enemy's AI, the goal it is at or its group.
fn receiver(method: &str) -> Option<&'static str> {
    const AI: [&str; 16] = [
        "AddTopGoal",
        "DoEzAction",
        "GetDist",
        "GetExistMesh",
        "GetHpRate",
        "GetMapHitRadius",
        "GetNpcThinkParamID",
        "GetRandam",
        "GetStringIndexedNumber",
        "GetToTargetAngle",
        "HasSpecialEffect",
        "IsFinishTimer",
        "IsInsideTarget",
        "IsInterupt",
        "Replaning",
        "SetStringIndexedNumber",
    ];
    const GOAL: [&str; 6] = [
        "AddSubGoal",
        "ClearSubGoal",
        "GetLastSubGoalResult",
        "GetLatestAddGoalFunc",
        "GetLife",
        "GetSubGoalNum",
    ];
    const PLATOON: [&str; 4] = [
        "SetBaseMoveRate",
        "SetEnablePlatoonMove",
        "SetFormationParam",
        "SetFormationType",
    ];
    [("ai", &AI[..]), ("goal", &GOAL), ("platoon", &PLATOON)]
        .into_iter()
        .find(|(_, methods)| methods.iter().any(|name| method.starts_with(name)))
        .map(|(name, _)| name)
}

/// How much a name says. The most telling one is taken, else the first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Tells {
    /// Only that it is drawn, or what it is held against.
    Random,
    /// What it is counted from.
    Near,
    /// What it is given as.
    Use,
    Value,
}

type Suggestion = (Tells, Cow<'static, str>);

/// The name for what `call` gives.
fn result(call: &Call) -> Option<Suggestion> {
    let Some(method) = call.method.as_deref() else {
        // `GetUsageId_Sword(…)` gives a `usageId`.
        let Expr::Global(function) = &call.callee else {
            return None;
        };
        let what = ["Get", "Select"]
            .iter()
            .find_map(|verb| function.strip_prefix(verb))?;
        let what = what.split('_').next()?;
        return Some((Tells::Near, lower(what).into()));
    };
    let first = call.args.first();
    let number = || match call.args.last()? {
        Expr::Number(id) if *id >= 0. && id.fract() == 0. => Some(*id as u64),
        _ => None,
    };
    let name = match method {
        "GetRandam_Int" | "GetRandam_Float" => return Some((Tells::Random, "random".into())),
        // How it is used says more.
        "GetParam" => return Some((Tells::Random, "param".into())),
        "GetDist" => return Some((Tells::Value, "distance".into())),
        "GetExcelParam" => match first? {
            // `AI_EXCEL_THINK_PARAM_TYPE__thinkAttr_doAdmirer`.
            Expr::Global(param) => lower(param.rsplit_once('_')?.1),
            _ => return None,
        },
        "GetStringIndexedNumber" => match first? {
            Expr::String(name) => name.to_string(),
            _ => return None,
        },
        "GetNumber" => format!("number{}", number()?),
        "GetTimer" => format!("timer{}", number()?),
        "HasSpecialEffectId" => format!("hasEffect{}", number()?),
        _ if method.starts_with("Is") || method.starts_with("Has") => lower(method),
        _ => lower((method.strip_prefix("Dbg").unwrap_or(method)).strip_prefix("Get")?),
    };
    Some((Tells::Value, name.into()))
}

/// `HpRate` as `hpRate`.
fn lower(name: &str) -> String {
    let mut chars = name.chars();
    let first = chars.next().map(|first| first.to_ascii_lowercase());
    first.into_iter().chain(chars).collect()
}

/// The name for a variable that holds `value`.
fn value(value: &Expr) -> Option<Suggestion> {
    match value {
        Expr::Call(call) => result(call),
        Expr::Global(name) if name.starts_with("TARGET_") => Some((Tells::Near, "target".into())),
        Expr::Global(name) if name.starts_with("AI_DIR_TYPE_") => {
            Some((Tells::Near, "direction".into()))
        }
        Expr::Paren(inner) => self::value(inner),
        // `ai:GetDist(…) - 3` is still a distance.
        Expr::Binary(_, sides) => match (&sides.0, &sides.1) {
            (one, Expr::Number(_)) | (Expr::Number(_), one) => {
                let (tells, name) = self::value(one)?;
                Some((tells.min(Tells::Near), name))
            }
            _ => None,
        },
        _ => None,
    }
}

/// Keep `found` if it says more than what is `known`.
fn better(known: &mut Option<Suggestion>, found: Suggestion) {
    if known.as_ref().is_none_or(|(known, _)| found.0 > *known) && names::is_name(&found.1) {
        *known = Some(found);
    }
}

/// What is added up in `expr`, from the left.
fn sum<'a>(expr: &'a Expr, terms: &mut Vec<&'a Expr>) {
    match expr {
        Expr::Binary(Binary::Add, sides) => {
            sum(&sides.0, terms);
            sum(&sides.1, terms);
        }
        Expr::Paren(inner) => sum(inner, terms),
        _ => terms.push(expr),
    }
}

/// The names found for the variables of a function.
struct Found {
    names: Vec<Option<Suggestion>>,
    /// The same for what it uses of the functions around it.
    captured: Vec<Option<Suggestion>>,
    referenced: Vec<bool>,
    /// Locals that get another value.
    assigned: Vec<usize>,
    /// Locals set from another one, in the same way as `captures`.
    copies: Vec<(usize, usize)>,
    /// Locals set from a captured value, possibly with a constant offset.
    captures: Vec<(usize, usize)>,
    globals: FxHashSet<Name>,
    /// The functions made in it.
    inner: Vec<usize>,
}

impl Found {
    fn new(function: &Function) -> Self {
        let mut names = vec![None; function.locals.len()];
        let shared = names::shared(&function.name);
        if function.params <= shared.len() {
            for (name, shared) in names.iter_mut().zip(&shared[..function.params]) {
                *name = Some((Tells::Value, (*shared).into()));
            }
        }
        Self {
            names,
            captured: vec![None; function.upvalues.len()],
            referenced: vec![false; function.locals.len()],
            assigned: Vec::new(),
            copies: Vec::new(),
            captures: Vec::new(),
            globals: FxHashSet::default(),
            inner: Vec::new(),
        }
    }

    /// What only the whole function shows.
    fn finish(&mut self) {
        // They still need a name of their own to be assigned to.
        for local in std::mem::take(&mut self.assigned) {
            if !self.referenced[local] {
                self.referenced[local] = true;
                self.tell(local, Some((Tells::Random, "unused".into())));
            }
        }
        for (copy, from) in std::mem::take(&mut self.copies) {
            if matches!(&self.names[copy], Some((Tells::Use, name)) if is_distance(name)) {
                self.tell(from, Some((Tells::Random, "baseDist".into())));
            }
        }
    }

    fn tell(&mut self, local: usize, found: Option<Suggestion>) {
        if let Some(found) = found {
            better(&mut self.names[local], found);
        }
    }

    /// The same for `expr` if it is a variable.
    fn tell_of(&mut self, expr: &Expr, tells: Tells, name: &'static str) {
        let known = match expr {
            Expr::Local(local) => &mut self.names[*local],
            Expr::Upvalue(index) => &mut self.captured[*index],
            _ => return,
        };
        better(known, (tells, name.into()));
    }

    /// Whether `expr` holds what `name` stands for, whatever its number is.
    fn is(&self, expr: &Expr, name: &str) -> bool {
        matches!(expr, Expr::Local(local)
            if matches!(&self.names[*local], Some((_, known)) if known == name))
    }

    /// The odds that a condition holds a draw against, if it does.
    fn odds<'a>(&self, condition: &'a Expr) -> Option<Vec<&'a Expr>> {
        let Expr::Binary(
            Binary::Less | Binary::LessEqual | Binary::Greater | Binary::GreaterEqual,
            sides,
        ) = condition
        else {
            return None;
        };
        let (one, other) = &**sides;
        let odds = match (self.is(one, "random"), self.is(other, "random")) {
            (true, false) => other,
            (false, true) => one,
            _ => return None,
        };
        let mut terms = Vec::new();
        sum(odds, &mut terms);
        Some(terms)
    }

    /// `if random <= a then Act01() elseif random <= a + b then Act02() …`:
    /// the last of each sum is how likely that act is.
    fn chances(&mut self, arms: &[Arm]) {
        for (at, arm) in arms.iter().enumerate() {
            let Some(terms) = self.odds(&arm.condition) else {
                continue;
            };
            // On its own it may also be the odds of everything up to here.
            let adds_up = match terms.as_slice() {
                [_] => {
                    at == 0
                        && arms.get(1).is_none_or(|next| {
                            self.odds(&next.condition).is_none_or(|next| next.len() > 1)
                        })
                }
                _ => true,
            };
            let act = arm.body.iter().find_map(|stat| match &stat.kind {
                StatKind::Call(Expr::Call(call)) => match &call.callee {
                    Expr::Global(name) => super::marks::act(name),
                    _ => None,
                },
                _ => None,
            });
            if let (true, Some(Expr::Local(last)), Some(act)) = (adds_up, terms.last(), act) {
                let name = format!("act{act:02}Odds").into();
                self.tell(*last, Some((Tells::Use, name)));
            }
        }
    }

    /// Everything that is added up in `expr` is the odds of something.
    fn all_odds(&mut self, expr: &Expr) {
        let mut terms = Vec::new();
        sum(expr, &mut terms);
        if terms.len() > 1 {
            for term in terms {
                self.tell_of(term, Tells::Near, "odds");
            }
        }
    }

    fn given(&mut self, local: usize, expr: &Expr) {
        self.tell(local, value(expr));
        let source = match expr {
            Expr::Binary(Binary::Add | Binary::Subtract, sides)
                if matches!(sides.1, Expr::Number(_)) =>
            {
                &sides.0
            }
            _ => expr,
        };
        match source {
            Expr::Upvalue(index) => self.captures.push((local, *index)),
            Expr::Local(from) => self.copies.push((local, *from)),
            _ => {}
        }
    }

    /// What `one` is compared to `other` for.
    fn compared(&mut self, one: &Expr, other: &Expr) {
        if self.is(one, "random") {
            self.all_odds(other);
            self.tell_of(other, Tells::Random, "threshold");
        } else if self.is(one, "distance") {
            self.tell_of(other, Tells::Random, "dist");
        }
    }

    /// What `value` is as a part of `table`.
    fn stored(&mut self, table: &Expr, value: &Expr) {
        if self.is(table, "probabilities") {
            match value {
                Expr::Binary(Binary::Multiply, factors) if matches!(factors.0, Expr::Number(_)) => {
                    self.tell_of(&factors.1, Tells::Near, "weightScale");
                }
                value => self.tell_of(value, Tells::Near, "weight"),
            }
        } else if self.is(table, "paramTbls")
            && let Expr::Table(fields) = value
            && let Some(Field::Item(first)) = fields.first()
        {
            // What the shared acts are given: how close they get, …
            self.tell_of(first, Tells::Near, "baseDist");
        }
    }

    fn block(&mut self, block: &Block) {
        block.iter().for_each(|stat| self.stat(stat));
    }

    fn all(&mut self, values: &[Expr]) {
        values.iter().for_each(|value| self.expr(value));
    }

    fn stat(&mut self, stat: &Stat) {
        match &stat.kind {
            StatKind::Local { locals, values } => {
                for (local, given) in locals.iter().zip(values) {
                    self.given(*local, given);
                }
                self.all(values);
            }
            StatKind::Assign { targets, values } => {
                for (target, given) in targets.iter().zip(values) {
                    if let Expr::Local(local) = target {
                        self.given(*local, given);
                    } else if let Expr::Index(index) = target {
                        self.stored(&index.0, given);
                    }
                }
                for target in targets {
                    match target {
                        Expr::Local(local) => self.assigned.push(*local),
                        target => self.expr(target),
                    }
                }
                self.all(values);
            }
            StatKind::Call(call) => self.expr(call),
            StatKind::Function { target, function } => {
                self.expr(target);
                self.inner.push(*function);
            }
            StatKind::LocalFunction { function, .. } => self.inner.push(*function),
            StatKind::If { arms, otherwise } => {
                self.chances(arms);
                for Arm {
                    condition, body, ..
                } in arms
                {
                    self.expr(condition);
                    self.block(body);
                }
                otherwise.iter().for_each(|block| self.block(block));
            }
            StatKind::While { condition, body } => {
                self.expr(condition);
                self.block(body);
            }
            StatKind::Repeat { body, until } => {
                self.block(body);
                self.expr(until);
            }
            StatKind::NumericFor {
                local,
                start,
                limit,
                step,
                body,
            } => {
                self.tell(*local, Some((Tells::Random, "i".into())));
                [Some(start), Some(limit), step.as_ref()]
                    .into_iter()
                    .flatten()
                    .for_each(|value| self.expr(value));
                self.block(body);
            }
            StatKind::GenericFor {
                locals,
                values,
                body,
            } => {
                if let [Expr::Call(call)] = values.as_slice()
                    && let Expr::Global(function) = &call.callee
                    && matches!(&**function, "pairs" | "ipairs")
                {
                    let names = [if **function == *"pairs" { "key" } else { "i" }, "value"];
                    for (local, name) in locals.iter().zip(names) {
                        self.tell(*local, Some((Tells::Random, name.into())));
                    }
                }
                self.all(values);
                self.block(body);
            }
            StatKind::Do(body) => self.block(body),
            StatKind::Return(values) => {
                for value in values {
                    self.tell_of(value, Tells::Random, "result");
                }
                self.all(values);
            }
            StatKind::Break | StatKind::Unread(_) => {}
        }
    }

    fn expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Global(name) => {
                self.globals.insert(name.clone());
            }
            Expr::Function(function) => self.inner.push(*function),
            Expr::Binary(
                Binary::Less | Binary::LessEqual | Binary::Greater | Binary::GreaterEqual,
                both,
            ) => {
                self.compared(&both.0, &both.1);
                self.compared(&both.1, &both.0);
                self.expr(&both.0);
                self.expr(&both.1);
            }
            Expr::Index(both) | Expr::Binary(_, both) => {
                self.expr(&both.0);
                self.expr(&both.1);
            }
            Expr::Call(call) => {
                if let Some(method) = &call.method {
                    if let Some(name) = receiver(method) {
                        self.tell_of(&call.callee, Tells::Value, name);
                    }
                    if let ("GetRandam_Int", [_, most]) = (&**method, call.args.as_slice()) {
                        self.all_odds(most);
                    }
                }
                for (index, given) in call.args.iter().enumerate() {
                    if matches!(given, Expr::Local(_) | Expr::Upvalue(_))
                        && let Some(name) = argument(call, index)
                    {
                        self.tell_of(given, Tells::Use, name);
                    }
                }
                self.expr(&call.callee);
                self.all(&call.args);
            }
            Expr::Paren(inner) | Expr::Unary(_, inner) => self.expr(inner),
            Expr::Table(fields) => fields.iter().for_each(|field| match field {
                Field::Item(value) => self.expr(value),
                Field::Keyed(key, value) => {
                    self.expr(key);
                    self.expr(value);
                }
            }),
            Expr::Local(local) => self.referenced[*local] = true,
            Expr::Nil | Expr::Bool(_) | Expr::Number(_) | Expr::String(_) | Expr::Upvalue(_) => {}
        }
    }
}

/// Gives out the names, so that none hides another that can be seen from where
/// it is: only then the text still means the same.
struct Giving<'a> {
    found: Vec<Option<Suggestion>>,
    /// Names that belong to something else in the function.
    taken: &'a FxHashSet<Name>,
    locals: &'a mut [super::Local],
    group_unused: bool,
    /// The variables that can be seen.
    seen: Vec<usize>,
}

impl Giving<'_> {
    fn declare(&mut self, local: usize) {
        if let Some((_, name)) = self.found[local].take() {
            let free = |name: &str| {
                !self.taken.contains(name)
                    && !(self.seen.iter()).any(|other| &*self.locals[*other].name == name)
            };
            let mut numbered =
                (2..).map(
                    |number| match name.ends_with(|c: char| c.is_ascii_digit()) {
                        true => format!("{name}_{number}"),
                        false => format!("{name}{number}"),
                    },
                );
            if free(&name) {
                self.locals[local].name = Arc::from(&*name);
            } else if let Some(name) = numbered.find(|name| free(name)) {
                self.locals[local].name = Arc::from(name);
            }
        }
        self.seen.push(local);
    }

    fn block(&mut self, block: &mut Block, with: &[usize]) {
        let outside = self.seen.len();
        with.iter().for_each(|local| self.declare(*local));
        for stat in &mut *block {
            match &mut stat.kind {
                StatKind::Local { locals, .. } => {
                    locals.iter().for_each(|local| self.declare(*local));
                }
                StatKind::LocalFunction { local, .. } => self.declare(*local),
                StatKind::If { arms, otherwise } => {
                    arms.iter_mut()
                        .for_each(|arm| self.block(&mut arm.body, &[]));
                    otherwise
                        .iter_mut()
                        .for_each(|block| self.block(block, &[]));
                }
                StatKind::While { body, .. } | StatKind::Repeat { body, .. } => {
                    self.block(body, &[]);
                }
                StatKind::Do(body) => self.block(body, &[]),
                StatKind::NumericFor { local, body, .. } => self.block(body, &[*local]),
                StatKind::GenericFor { locals, body, .. } => self.block(body, locals),
                _ => {}
            }
        }
        self.seen.truncate(outside);
        if self.group_unused {
            block.dedup_by(|next, previous| self.group(next, previous));
        }
    }

    /// Keep the registers, but give a run of unused constants one line.
    fn group(&self, next: &mut Stat, previous: &mut Stat) -> bool {
        let StatKind::Local { locals, values } = &mut previous.kind else {
            return false;
        };
        let StatKind::Local {
            locals: more,
            values: given,
        } = &mut next.kind
        else {
            return false;
        };
        let unused = |local: &usize| &*self.locals[*local].name == "_";
        let constant = |value: &Expr| matches!(value, Expr::Number(_) | Expr::Bool(_));
        if locals.len() >= 8
            || locals.len() != values.len()
            || more.len() != 1
            || given.len() != 1
            || !locals.iter().chain(&*more).all(unused)
            || !values.iter().chain(&*given).all(constant)
        {
            return false;
        }
        locals.append(more);
        values.append(given);
        previous.code.end = next.code.end;
        true
    }
}

/// A script often gives each act a distance at the top of the file. The
/// chunk and every function that uses such a variable share its name, which
/// has a number, as none of them can know what the others call theirs.
fn share(functions: &mut [Function], found: &[Found]) {
    let Some((main, nested)) = functions.split_first_mut() else {
        return;
    };
    if main.locals.is_empty() {
        return;
    }
    let mut sources: FxHashMap<_, Option<Suggestion>> = FxHashMap::default();
    for (function, found) in nested.iter().zip(&found[1..]) {
        let copied = found.captures.iter().filter_map(|&(local, index)| {
            let name = found.names[local].as_ref()?;
            (name.0 == Tells::Use && is_distance(&name.1)).then_some((index, name))
        });
        let used = found.captured.iter().enumerate();
        let used = used.filter_map(|(index, name)| Some((index, name.as_ref()?)));
        for (index, (tells, name)) in copied.chain(used) {
            let name = if is_distance(name) {
                "baseDist".into()
            } else {
                name.clone()
            };
            if let Some(source) = function.upvalues.get(index) {
                better(
                    sources.entry(Arc::as_ptr(source)).or_default(),
                    (*tells, name),
                );
            }
        }
    }
    if sources.is_empty() {
        return;
    }
    let mut taken: FxHashSet<Name> = found[0].globals.clone();
    for function in nested.iter().chain([&*main]) {
        let known = function.locals.iter().filter(|local| local.known);
        taken.extend(known.map(|local| local.name.clone()));
    }
    let mut renamed = FxHashMap::default();
    let mut counts: FxHashMap<Cow<'static, str>, u32> = FxHashMap::default();
    for local in &mut main.locals {
        let key = Arc::as_ptr(&local.name);
        if !local.known
            && let Some(Some((_, name))) = sources.get(&key)
        {
            let count = counts.entry(name.clone()).or_default();
            let next = loop {
                *count += 1;
                let next: Name = match name.ends_with(|last: char| last.is_ascii_digit()) {
                    true => format!("{name}_{count}"),
                    false => format!("{name}{count}"),
                }
                .into();
                if taken.insert(next.clone()) {
                    break next;
                }
            };
            local.name = next.clone();
            renamed.insert(key, next);
        }
    }
    for up in nested.iter_mut().flat_map(|f| &mut f.upvalues) {
        if let Some(name) = renamed.get(&Arc::as_ptr(up)) {
            *up = name.clone();
        }
    }
}

fn is_distance(name: &str) -> bool {
    name == "dist" || name.ends_with("Dist")
}

/// Names the variables of all `functions` that only have a number so far.
pub(super) fn name(functions: &mut [Function]) {
    let read = functions.iter().map(|function| {
        let mut found = Found::new(function);
        // The chunk usually only defines functions. With no variables of
        // its own it need not collect every global in the script.
        if function.depth != 0 || !function.locals.is_empty() {
            found.block(&function.body);
            found.finish();
        }
        found
    });
    let mut all: Vec<Found> = read.collect();
    // A variable would hide a global from the functions inside too. Those
    // come after the one they are in.
    for index in (0..all.len()).rev() {
        let (outer, nested) = all.split_at_mut(index + 1);
        let found = &mut outer[index];
        for &inner in &found.inner {
            found
                .globals
                .extend(nested[inner - index - 1].globals.iter().cloned());
        }
    }
    share(functions, &all);
    let discard: Name = "_".into();
    for (index, found) in all.into_iter().enumerate() {
        let function = &functions[index];
        if function.locals.is_empty() {
            continue;
        }
        let Found {
            mut names,
            mut referenced,
            globals: mut taken,
            inner,
            ..
        } = found;
        // The functions inside know a variable they use by its name.
        let used = inner.iter().flat_map(|inner| &functions[*inner].upvalues);
        let used: FxHashSet<&Name> = used.collect();
        for (index, (local, name)) in function.locals.iter().zip(&mut names).enumerate() {
            if local.known || used.contains(&local.name) {
                *name = None;
                referenced[index] = true;
            }
            if name.is_none() {
                taken.insert(local.name.clone());
            }
        }
        taken.extend(function.upvalues.iter().cloned());
        let function = &mut functions[index];
        // An underscore may itself be a global, an upvalue or a real name.
        let mut group_unused = false;
        if !taken.contains("_") {
            for (index, local) in function.locals.iter_mut().enumerate() {
                if !referenced[index] && names[index].is_none() {
                    local.name = discard.clone();
                    group_unused = true;
                }
            }
            if group_unused {
                taken.insert(discard.clone());
            }
        }
        let mut giving = Giving {
            found: names,
            taken: &taken,
            locals: &mut function.locals,
            group_unused,
            seen: Vec::new(),
        };
        let parameters: Vec<usize> = (0..function.params).collect();
        giving.block(&mut function.body, &parameters);
    }
}
