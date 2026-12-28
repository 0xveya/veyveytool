use super::condition::Bindings;
use super::{Action, Block, Condition, Id};
use crate::expr::{self, Bin, Expr, Stmt};
use serde::Serialize;
use std::collections::BTreeMap;

/// Accumulate one path as the caller follows the chart. Missing information
/// stays unknown until the script overwrites it.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Weights {
    #[serde(skip)]
    locals: Bindings,
    pub values: BTreeMap<u32, Option<f64>>,
    pub sources: BTreeMap<u32, Id>,
    pub functions: BTreeMap<u32, String>,
    pub defaults: BTreeMap<u32, Vec<String>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Choice {
    pub act: u32,
    pub weight: f64,
    /// Share of the positive total, in 0..=1.
    pub chance: f64,
    pub source: Id,
}

impl Weights {
    /// Supply the cooldown state for each relevant animation and values for
    /// dynamic expressions. Return None to leave a question unanswered.
    pub fn apply(
        &mut self,
        block: &Block,
        mut cooling: impl FnMut(u32, &str) -> Option<bool>,
        mut value: impl FnMut(&str) -> Option<f64>,
    ) {
        for step in &block.steps {
            let previous = match &step.action {
                Action::Weight { value, .. } => self.read(value),
                _ => None,
            };
            if matches!(step.action, Action::Other | Action::Weight { .. })
                && step.text.contains(" = ")
                && let Stmt::Assign(lhs, rhs) = expr::stmt(&step.text)
            {
                let updates: Vec<_> = lhs
                    .iter()
                    .enumerate()
                    .filter_map(|(i, e)| {
                        let Expr::Name(name) = e else { return None };
                        Some((name.clone(), rhs.get(i).and_then(|v| self.binding(v))))
                    })
                    .collect();
                for (name, v) in updates {
                    self.locals.remove(&name);
                    if let Some(v) = v {
                        self.locals.insert(name, v);
                    }
                }
            }
            let (act, weight) = match &step.action {
                Action::Weight { act, value: s } => (*act, previous.or_else(|| value(s))),
                Action::Cooldown {
                    act,
                    animation,
                    input,
                    seconds,
                    during,
                } => {
                    let before = self.values.get(input).copied().unwrap_or(Some(0.));
                    let after = match before {
                        Some(w) if w <= 0. => Some(0.),
                        Some(_) => match cooling(*animation, seconds) {
                            Some(true) => self.read(during).or_else(|| value(during)),
                            Some(false) => before,
                            None => None,
                        },
                        None => None,
                    };
                    if act == input && before == after {
                        continue;
                    }
                    (*act, after)
                }
                Action::Register { act, function } => {
                    self.functions.insert(*act, function.clone());
                    continue;
                }
                Action::Default { act, args } => {
                    self.defaults.insert(*act, args.clone());
                    continue;
                }
                Action::Act(act) => {
                    self.values.clear();
                    self.sources.clear();
                    (*act, Some(1.))
                }
                Action::Pick => break,
                _ => continue,
            };
            self.values.insert(act, weight.filter(|w| w.is_finite()));
            self.sources.insert(act, block.id);
        }
    }

    fn binding(&self, e: &Expr) -> Option<Expr> {
        if let Expr::Method(obj, method, args) = e
            && matches!(method.as_str(), "GetRandam_Int" | "GetRandam_Float")
        {
            let bounds = args
                .iter()
                .map(|a| Self::calc(a, self).map(Expr::Num))
                .collect::<Option<_>>()?;
            return Some(Expr::Method(obj.clone(), method.clone(), bounds));
        }
        Self::calc(e, self).filter(|n| n.is_finite()).map(Expr::Num)
    }

    /// Resolve a roll whose bounds were assigned on different incoming paths.
    /// Apply the block's steps first. Neither branch is selected here.
    pub fn condition(&self, c: &Condition) -> Condition {
        match c {
            Condition::Other(raw) => {
                let mut e = expr::expr(raw);
                if let Expr::Bin(_, a, b) = &mut e {
                    for side in [a, b] {
                        if let Some(Expr::Num(n)) = self.binding(side) {
                            **side = Expr::Num(n);
                        }
                    }
                }
                let resolved = Condition::parse(&e, &self.locals);
                if matches!(resolved, Condition::Other(_)) {
                    c.clone()
                } else {
                    resolved
                }
            }
            Condition::All(items) => {
                Condition::All(items.iter().map(|x| self.condition(x)).collect())
            }
            Condition::Any(items) => {
                Condition::Any(items.iter().map(|x| self.condition(x)).collect())
            }
            Condition::Not(x) => Condition::Not(Box::new(self.condition(x))),
            _ => c.clone(),
        }
    }

    fn calc(e: &Expr, weights: &Weights) -> Option<f64> {
        match e {
            Expr::Num(n) => Some(*n),
            Expr::Name(n) => match weights.locals.get(n)? {
                Expr::Num(v) => Some(*v),
                _ => None,
            },
            Expr::Neg(v) => Some(-Self::calc(v, weights)?),
            Expr::Bin(op, a, b) => {
                let (a, b) = (Self::calc(a, weights)?, Self::calc(b, weights)?);
                Some(match op {
                    Bin::Add => a + b,
                    Bin::Sub => a - b,
                    Bin::Mul => a * b,
                    Bin::Div => a / b,
                    _ => return None,
                })
            }
            Expr::Index(_, index) => {
                let act = super::condition::id(index)?;
                weights.values.get(&act).copied().flatten()
            }
            _ => None,
        }
    }
    fn read(&self, value: &str) -> Option<f64> {
        value
            .parse()
            .ok()
            .or_else(|| Self::calc(&expr::expr(value), self))
    }

    /// None when an unresolved weight could change the odds.
    pub fn odds(&self) -> Option<Vec<Choice>> {
        let total = self
            .values
            .values()
            .try_fold(0., |sum, v| Some(sum + (*v)?.max(0.)))?;
        let mut choices = Vec::new();
        for (&act, &weight) in &self.values {
            let weight = weight?;
            if weight > 0. {
                choices.push(Choice {
                    act,
                    weight,
                    chance: weight / total,
                    source: *self.sources.get(&act)?,
                });
            }
        }
        Some(choices)
    }
}
