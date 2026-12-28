//! What the parts of a script stand for: which number is an act, which an
//! animation. It follows from where they stand in calls the game knows, never
//! from the number itself.
use super::{Binary, Block, Call, Expr, Field, Function, Name, Stat, StatKind};
use std::ops::Range;

/// A part of the text with a meaning.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// Bytes of the text.
    pub span: Range<usize>,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// The move with this number, its function included.
    Act(u32),
    /// An animation of the character the script is for.
    Animation(u32),
    /// A goal by its name in the game, such as `GOAL_COMMON_Wait`.
    Goal(Name),
    SpEffect(i32),
    /// A number the script remembers: `ai:GetNumber(5)`.
    Number(i32),
    /// The same under a name: `ai:GetStringIndexedNumber("Run_Odds")`.
    StringNumber(Name),
    Timer(i32),
    /// An area being watched: `ai:IsInsideObserve(0)`.
    Observe(i32),
    Region(i32),
    EventFlag(i32),
    /// How likely an act is drawn, against the others.
    Weight {
        act: u32,
        value: f64,
    },
    /// How long an animation isn't used again.
    Cooldown {
        animation: u32,
        seconds: f64,
    },
    /// Another function of the script, as an index into it.
    Function(usize),
}

/// What an argument is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    Animation,
    SpEffect,
    Number,
    StringNumber,
    Timer,
    Observe,
    Region,
    EventFlag,
    /// The seconds of a cooldown; the argument with the animation.
    Cooldown(usize),
}

impl Role {
    /// The meaning of a plain number in this place.
    pub(super) fn of(self, value: f64) -> Option<Kind> {
        if value.fract() != 0.0 || !(0.0..2e9).contains(&value) {
            return None;
        }
        let id = value as i32;
        Some(match self {
            Self::Animation => Kind::Animation(id as u32),
            Self::SpEffect => Kind::SpEffect(id),
            Self::Number => Kind::Number(id),
            Self::Timer => Kind::Timer(id),
            Self::Observe => Kind::Observe(id),
            Self::Region => Kind::Region(id),
            Self::EventFlag => Kind::EventFlag(id),
            Self::StringNumber | Self::Cooldown(_) => return None,
        })
    }
}

/// Goals that play the animation in their third argument.
fn plays(goal: &str) -> bool {
    let Some(name) = goal.strip_prefix("GOAL_COMMON_") else {
        return false;
    };
    matches!(
        name,
        "Attack"
            | "AttackImmediateAction"
            | "AttackNonCancel"
            | "AttackTunableSpin"
            | "ContinueAttack"
            | "NonspinningAttack"
            | "NonspinningComboAttack"
            | "NonspinningComboFinal"
            | "GuardBreakAttack"
            | "GuardBreakTunable"
            | "DashAttack"
            | "EndureAttack"
            | "SpinStep"
            | "ApproachStep"
            | "WaitWithAnime"
    ) || name.starts_with("Combo")
}

/// What argument `index` of `call` is for.
pub(super) fn role(call: &Call, index: usize) -> Option<Role> {
    let name: &str = match (&call.method, &call.callee) {
        (Some(method), _) => method,
        (None, Expr::Global(name)) => name,
        _ => return None,
    };
    Some(match (name, index) {
        ("AddSubGoal" | "AddTopGoal" | "AddFinallySubGoal" | "AddSubGoal_Front", 2) => {
            match call.args.first() {
                Some(Expr::Global(goal)) if plays(goal) => Role::Animation,
                _ => return None,
            }
        }
        ("SetCoolTime", 2)
        | ("RegistAttackTimeInterval", 0)
        | ("GetAttackPassedTime" | "GetRemainingAttackCoolTime", 0)
        | ("EnableUnfavorableAttackCheck", 1)
        | ("Approach_and_Attack_Act", 5) => Role::Animation,
        ("SetCoolTime", 3) => Role::Cooldown(2),
        ("RegistAttackTimeInterval", 1) => Role::Cooldown(0),
        (
            "HasSpecialEffectId"
            | "AddObserveSpecialEffectAttribute"
            | "DeleteObserveSpecialEffectAttribute"
            | "GetSpecialEffectActivateInterruptId",
            _,
        ) if index + 1 == call.args.len() => Role::SpEffect,
        ("GetNumber" | "SetNumber", 0) => Role::Number,
        ("GetStringIndexedNumber" | "SetStringIndexedNumber", 0) => Role::StringNumber,
        ("GetTimer" | "SetTimer" | "IsFinishTimer", 0) => Role::Timer,
        (
            "AddObserveArea"
            | "AddObserveRegion"
            | "AddObserveChrDmySphere"
            | "DeleteObserve"
            | "IsInsideObserve",
            0,
        ) => Role::Observe,
        ("IsInsideTargetRegion", 1) | ("IsInsideMsbRegion", 3) | ("AddObserveRegion", 2) => {
            Role::Region
        }
        ("GetEventFlag" | "SetEventFlag" | "GetEventFlagValue" | "IsCompleteEvent", 0) => {
            Role::EventFlag
        }
        _ => return None,
    })
}

/// The number at the end of `Foo_Act13`.
pub(super) fn act(name: &str) -> Option<u32> {
    let (rest, number) = name.rsplit_once("Act")?;
    let is_act = (rest.is_empty() || rest.ends_with('_'))
        && !number.is_empty()
        && number.bytes().all(|byte| byte.is_ascii_digit());
    is_act.then(|| number.parse().ok()).flatten()
}

/// What a variable is ever given.
#[derive(Clone, Debug, Default, PartialEq)]
enum Given {
    #[default]
    Nothing,
    Number(f64),
    /// A table with these numbers in it.
    Table(Vec<(f64, f64)>),
    /// A question about the special effect that just started.
    ActiveEffect,
    /// Something else, or not always the same.
    Various,
}

/// What the variables of a function are used for.
#[derive(Default)]
pub(super) struct Facts {
    given: Vec<Given>,
    roles: Vec<Option<Role>>,
    /// Tables with the weight, the function and the defaults of each act.
    acts: Vec<usize>,
    weights: Vec<usize>,
}

impl Facts {
    pub(super) fn of(function: &Function) -> Self {
        let mut facts = Self {
            given: vec![Given::Nothing; function.locals.len()],
            roles: vec![None; function.locals.len()],
            ..Self::default()
        };
        // Nothing is known about what a function is called with.
        facts.given[..function.params].fill(Given::Various);
        facts.block(&function.body);
        facts
    }

    /// What the numbers put in `local` stand for.
    pub(super) fn role_of(&self, local: usize) -> Option<Role> {
        self.roles.get(local).copied().flatten()
    }

    pub(super) fn is_act_table(&self, object: &Expr) -> bool {
        matches!(object, Expr::Local(local) if self.acts.contains(local))
    }

    pub(super) fn is_weight_table(&self, object: &Expr) -> bool {
        matches!(object, Expr::Local(local) if self.weights.contains(local))
    }

    /// The number `expr` always is.
    pub(super) fn number(&self, expr: &Expr) -> Option<f64> {
        match expr {
            Expr::Number(value) => Some(*value),
            Expr::Paren(value) => self.number(value),
            Expr::Local(local) => match self.given.get(*local)? {
                Given::Number(value) => Some(*value),
                _ => None,
            },
            Expr::Index(index) => {
                let (Expr::Local(table), key) = (&index.0, self.number(&index.1)?) else {
                    return None;
                };
                let Given::Table(fields) = self.given.get(*table)? else {
                    return None;
                };
                let field = fields.iter().find(|(at, _)| *at == key)?;
                Some(field.1)
            }
            _ => None,
        }
    }

    /// Whether `expr` is the special effect that just started, which numbers
    /// are compared with.
    pub(super) fn is_active_effect(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Local(local) => self.given.get(*local) == Some(&Given::ActiveEffect),
            Expr::Call(call) => (call.method.as_deref())
                .is_some_and(|name| name == "GetSpecialEffectActivateInterruptType"),
            _ => false,
        }
    }

    fn give(&mut self, local: usize, value: Option<&Expr>) {
        let given = match value {
            Some(Expr::Number(value)) => Given::Number(*value),
            Some(Expr::Table(fields)) => {
                let mut numbers = Vec::new();
                let mut item = 0.0;
                for field in fields {
                    match field {
                        Field::Item(value) => {
                            item += 1.0;
                            if let Expr::Number(value) = value {
                                numbers.push((item, *value));
                            }
                        }
                        Field::Keyed(Expr::Number(key), Expr::Number(value)) => {
                            numbers.push((*key, *value));
                        }
                        Field::Keyed(..) => {}
                    }
                }
                Given::Table(numbers)
            }
            Some(value) if self.is_active_effect(value) => Given::ActiveEffect,
            _ => Given::Various,
        };
        if let Some(before) = self.given.get_mut(local) {
            *before = if matches!(before, Given::Nothing) || *before == given {
                given
            } else {
                Given::Various
            };
        }
    }

    fn block(&mut self, block: &Block) {
        for Stat { kind, .. } in block {
            match kind {
                StatKind::Local { locals, values } => {
                    for (at, local) in locals.iter().enumerate() {
                        // Declared only: what it holds comes later.
                        if !values.is_empty() {
                            self.give(*local, values.get(at));
                        }
                    }
                    values.iter().for_each(|value| self.expr(value));
                }
                StatKind::Assign { targets, values } => {
                    for (at, target) in targets.iter().enumerate() {
                        match target {
                            Expr::Local(local) => self.give(*local, values.get(at)),
                            Expr::Index(index) => {
                                // A field that changes is no constant.
                                if let Expr::Local(table) = index.0
                                    && let Some(Given::Table(fields)) = self.given.get_mut(table)
                                {
                                    match index.1 {
                                        Expr::Number(key) => fields.retain(|(at, _)| *at != key),
                                        _ => fields.clear(),
                                    }
                                }
                            }
                            _ => {}
                        }
                        self.expr(target);
                    }
                    values.iter().for_each(|value| self.expr(value));
                }
                StatKind::Call(call) => self.expr(call),
                StatKind::Function { .. } | StatKind::Break | StatKind::Unread(_) => {}
                StatKind::LocalFunction { local, .. } => self.give(*local, None),
                StatKind::If { arms, otherwise } => {
                    for arm in arms {
                        self.expr(&arm.condition);
                        self.block(&arm.body);
                    }
                    if let Some(block) = otherwise {
                        self.block(block);
                    }
                }
                StatKind::While {
                    condition: value,
                    body,
                }
                | StatKind::Repeat { until: value, body } => {
                    self.expr(value);
                    self.block(body);
                }
                StatKind::NumericFor {
                    local,
                    start,
                    limit,
                    step,
                    body,
                } => {
                    self.give(*local, None);
                    self.expr(start);
                    self.expr(limit);
                    if let Some(step) = step {
                        self.expr(step);
                    }
                    self.block(body);
                }
                StatKind::GenericFor {
                    locals,
                    values,
                    body,
                } => {
                    locals.iter().for_each(|local| self.give(*local, None));
                    values.iter().for_each(|value| self.expr(value));
                    self.block(body);
                }
                StatKind::Do(body) => self.block(body),
                StatKind::Return(values) => values.iter().for_each(|value| self.expr(value)),
            }
        }
    }

    fn expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Index(sides) => {
                self.expr(&sides.0);
                self.expr(&sides.1);
            }
            Expr::Binary(op, sides) => {
                if matches!(op, Binary::Equal | Binary::Unequal) {
                    for (one, other) in [(&sides.0, &sides.1), (&sides.1, &sides.0)] {
                        if self.is_active_effect(one) {
                            self.used_as(other, Role::SpEffect);
                        }
                    }
                }
                self.expr(&sides.0);
                self.expr(&sides.1);
            }
            Expr::Unary(_, value) | Expr::Paren(value) => self.expr(value),
            Expr::Table(fields) => {
                for field in fields {
                    match field {
                        Field::Item(value) => self.expr(value),
                        Field::Keyed(key, value) => {
                            self.expr(key);
                            self.expr(value);
                        }
                    }
                }
            }
            Expr::Call(call) => {
                self.call(call);
                self.expr(&call.callee);
                call.args.iter().for_each(|arg| self.expr(arg));
            }
            _ => {}
        }
    }

    fn call(&mut self, call: &Call) {
        for (index, arg) in call.args.iter().enumerate() {
            if let Some(role) = role(call, index) {
                self.used_as(arg, role);
            }
        }
        // The game's own functions for drawing an act.
        let tables: [usize; 3] = match &call.callee {
            Expr::Global(name) if **name == *"Common_Clear_Param" => [0, 1, 2],
            Expr::Global(name) if name.starts_with("Common_Battle_Activate") => [2, 3, 5],
            _ => return,
        };
        for (at, index) in tables.into_iter().enumerate() {
            if let Some(Expr::Local(table)) = call.args.get(index)
                && !self.acts.contains(table)
            {
                self.acts.push(*table);
                if at == 0 {
                    self.weights.push(*table);
                }
            }
        }
    }

    fn used_as(&mut self, value: &Expr, role: Role) {
        match value {
            Expr::Local(local) => {
                if let Some(slot) = self.roles.get_mut(*local) {
                    slot.get_or_insert(role);
                }
            }
            Expr::Paren(value) => self.used_as(value, role),
            Expr::Binary(Binary::And | Binary::Or, sides) => {
                self.used_as(&sides.0, role);
                self.used_as(&sides.1, role);
            }
            _ => {}
        }
    }
}
