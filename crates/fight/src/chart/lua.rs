use super::condition::{Bindings, id, resolve, text};
use super::{Action, Block, Chart, Condition, Exit, Id, Page, Step};
use crate::expr::{self, Expr, Stmt};
use crate::{Fight, act_number};
use std::collections::BTreeMap;
use veyveytool_luadec::{Exit as Jump, FunctionView};

impl Fight {
    pub fn chart(&self) -> Chart {
        Chart::from_lua(&self.functions)
    }
}

impl Chart {
    /// Build directly from the decompiled functions, without running Activate.
    pub fn from_lua(functions: &[FunctionView]) -> Self {
        let pages = functions
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let mut page = page(i, f);
                super::chances::settle_page(&mut page);
                page
            })
            .collect();
        let mut chart = Self {
            pages,
            ..Self::default()
        };
        chart.index();
        chart
    }
}

#[derive(Default)]
struct Tables {
    weights: String,
    defaults: String,
}

fn tables(f: &FunctionView) -> Tables {
    for s in f.graph.blocks.iter().flat_map(|b| &b.stmts) {
        if !s.text.contains("Battle_Activate(") {
            continue;
        }
        let call = match expr::stmt(&s.text) {
            Stmt::Call(e) => e,
            Stmt::Return(values) if !values.is_empty() => values[0].clone(),
            _ => continue,
        };
        if let Expr::Call(_, args) = call
            && args.len() >= 4
        {
            return Tables {
                weights: text(&args[2]),
                defaults: args.get(5).map(text).unwrap_or_default(),
            };
        }
    }
    Tables::default()
}

fn page(page: usize, f: &FunctionView) -> Page {
    let tables = tables(f);
    let mut blocks = BTreeMap::new();
    let mut incoming = BTreeMap::<usize, Bindings>::new();
    let mut parents = BTreeMap::<usize, usize>::new();
    for b in &f.graph.blocks {
        for target in match b.exit {
            Jump::Branch { yes, no, .. } => vec![yes, no],
            Jump::Goto(n) => vec![n],
            Jump::Return => vec![],
        } {
            *parents.entry(target).or_default() += 1;
            // Do not infer a constant across a loop.
            if target <= b.id {
                incoming.insert(target, Bindings::new());
            }
        }
    }
    let entry = f.graph.blocks.first().map_or(0, |b| b.id);
    for b in &f.graph.blocks {
        // Unreachable jumps after a return cannot invalidate a live binding.
        let reachable = b.id == entry || incoming.contains_key(&b.id);
        let mut names = incoming.remove(&b.id).unwrap_or_default();
        let steps = b
            .stmts
            .iter()
            .flat_map(|s| {
                let stmt = expr::stmt(&s.text);
                let action = action(&stmt, &tables, &names).unwrap_or(Action::Other);
                let mut out = Vec::new();
                if let Action::Pick = action
                    && let Stmt::Call(Expr::Call(_, args)) = &stmt
                {
                    inline_tables(&mut out, args, &names);
                }
                if let Stmt::Assign(lhs, rhs) = stmt {
                    for (i, l) in lhs.iter().enumerate() {
                        if let Expr::Name(n) = l {
                            names.remove(n);
                            if let Some(
                                v @ (Expr::Method(..) | Expr::Num(_) | Expr::Str(_) | Expr::Neg(_)),
                            ) = rhs.get(i)
                            {
                                names.insert(n.clone(), v.clone());
                            }
                        }
                    }
                }
                out.push(Step {
                    text: s.text.clone(),
                    action,
                });
                out
            })
            .collect();
        let mut send = |to: usize| {
            if reachable && to > b.id {
                incoming
                    .entry(to)
                    .and_modify(|m| m.retain(|n, v| names.get(n) == Some(v)))
                    .or_insert_with(|| names.clone());
            }
            to
        };
        let exit = match &b.exit {
            Jump::Return => Exit::Return,
            Jump::Goto(t) => Exit::Goto(send(*t)),
            Jump::Branch { cond, yes, no } => {
                let mut condition = Condition::parse(&expr::expr(cond), &names);
                if matches!(condition, Condition::Other(_)) {
                    condition = Condition::Other(cond.clone());
                }
                Exit::Branch {
                    condition,
                    yes: send(*yes),
                    no: send(*no),
                    tests: vec![(b.start, cond.clone())],
                }
            }
        };
        blocks.insert(
            b.id,
            Block {
                id: Id { page, block: b.id },
                start: b.start,
                end: b.end,
                steps,
                exit,
            },
        );
    }
    for b in f.graph.blocks.iter().rev() {
        group(&mut blocks, b.id, &parents);
    }
    Page {
        function: f.name.clone(),
        line: f.line,
        entry,
        blocks,
    }
}

// Lua compiles "A or B" as "if not A then test B else take the body".
// Merge only a single-entry, side-effect-free successor with a shared exit.
fn group(blocks: &mut BTreeMap<usize, Block>, at: usize, parents: &BTreeMap<usize, usize>) {
    let Some(Exit::Branch { yes, no, .. }) = blocks.get(&at).map(|b| &b.exit) else {
        return;
    };
    let (next, skip) = (*yes, *no);
    if next <= at || parents.get(&next) != Some(&1) {
        return;
    }
    let Some(child) = blocks.get(&next).filter(|b| b.steps.is_empty()) else {
        return;
    };
    let Exit::Branch { yes, no, .. } = child.exit else {
        return;
    };
    if yes != skip && no != skip {
        return;
    }
    let Some(child) = blocks.remove(&next) else {
        return;
    };
    let Some(b) = blocks.get_mut(&at) else { return };
    let Exit::Branch {
        condition,
        mut tests,
        ..
    } = std::mem::replace(&mut b.exit, Exit::Return)
    else {
        return;
    };
    let Exit::Branch {
        condition: rhs,
        tests: rest,
        ..
    } = child.exit
    else {
        return;
    };
    let condition = if skip == no {
        Condition::All(vec![condition, rhs])
    } else {
        Condition::Any(vec![condition.negate(), rhs])
    };
    tests.extend(rest);
    b.end = child.end;
    b.exit = Exit::Branch {
        condition,
        tests,
        yes,
        no,
    };
}

fn action(stmt: &Stmt, t: &Tables, names: &Bindings) -> Option<Action> {
    let value = |e: &Expr| text(resolve(e, names));
    let args = |a: &[Expr]| a.iter().map(value).collect::<Vec<_>>();
    let call = match stmt {
        Stmt::Assign(lhs, rhs) => {
            let r = rhs.first()?;
            if let Expr::Index(table, key) = lhs.first()? {
                let act = id(resolve(key, names))?;
                let table = text(table);
                if table == t.weights || table == "actPerArr" {
                    return Some(weight(act, r, names));
                }
                if let Some(a) = registration(act, r) {
                    return Some(a);
                }
                if table == t.defaults {
                    return default_act(act, r, names);
                }
            }
            if t.weights.is_empty()
                && let Expr::Name(n) = lhs.first()?
                && let Some(n) = n.strip_suffix("Per")
                && let Some(act) = act_number(n)
            {
                return Some(Action::Weight {
                    act,
                    value: text(r),
                });
            }
            r
        }
        Stmt::Call(e) => e,
        Stmt::Return(es) => es.first()?,
        _ => return None,
    };
    match call {
        Expr::Method(_, method, a) => Some(match method.as_str() {
            "AddSubGoal" | "AddTopGoal" | "AddFrontGoal" | "AddFinallySubGoal"
            | "AddSubGoal_Front" => {
                let goal = value(a.first()?);
                let animation = a.get(2).and_then(|e| id(resolve(e, names))).filter(|_| {
                    [
                        "Attack",
                        "Combo",
                        "SpinStep",
                        "GuardBreak",
                        "Endure",
                        "Anim",
                    ]
                    .iter()
                    .any(|k| goal.contains(k))
                });
                Action::Goal {
                    goal,
                    animation,
                    args: args(&a[1..]),
                }
            }
            "SetNumber" | "SetStringIndexedNumber" => Action::SetCounter {
                key: value(a.first()?),
                value: value(a.get(1)?),
            },
            "SetTimer" | "SetIdTimer" => Action::SetTimer {
                key: value(a.first()?),
                value: value(a.get(1)?),
            },
            "AddObserveSpecialEffectAttribute" => Action::Observe {
                who: value(a.first()?),
                effect: value(a.get(1)?).parse().ok()?,
            },
            _ => return None,
        }),
        Expr::Call(f, a) => {
            let function = text(f);
            if function.ends_with("Battle_Activate") {
                Some(Action::Pick)
            } else if function.contains("Approach") {
                Some(Action::Approach {
                    function,
                    args: args(a),
                })
            } else {
                act_number(&function).map(Action::Act)
            }
        }
        _ => None,
    }
}

fn weight(act: u32, r: &Expr, names: &Bindings) -> Action {
    if let Expr::Call(f, a) = r
        && text(f) == "SetCoolTime"
        && a.len() >= 6
        && let Expr::Index(_, key) = &a[4]
        && let Some(input) = id(resolve(key, names))
        && let Some(animation) = id(resolve(&a[2], names))
    {
        return Action::Cooldown {
            act,
            input,
            animation,
            seconds: text(resolve(&a[3], names)),
            during: text(resolve(&a[5], names)),
        };
    }
    Action::Weight {
        act,
        value: text(r),
    }
}

fn registration(act: u32, r: &Expr) -> Option<Action> {
    if let Expr::Call(f, a) = r
        && text(f) == "REGIST_FUNC"
    {
        return Some(Action::Register {
            act,
            function: text(a.get(2)?),
        });
    }
    None
}

fn default_act(act: u32, r: &Expr, names: &Bindings) -> Option<Action> {
    let Expr::Table(fields) = r else { return None };
    Some(Action::Default {
        act,
        args: fields
            .iter()
            .map(|(_, e)| text(resolve(e, names)))
            .collect(),
    })
}

// Straight-line functions can pass populated table constructors to the pick.
fn inline_tables(out: &mut Vec<Step>, args: &[Expr], names: &Bindings) {
    for index in [2, 3, 5] {
        let Some(Expr::Table(fields)) = args.get(index) else {
            continue;
        };
        let mut sequence = 0;
        for (k, v) in fields {
            let act = match k {
                Some(e) => match id(resolve(e, names)) {
                    Some(n) => n,
                    None => continue,
                },
                None => {
                    sequence += 1;
                    sequence
                }
            };
            let action = match index {
                2 => Some(weight(act, v, names)),
                3 => registration(act, v),
                _ => default_act(act, v, names),
            };
            if let Some(action) = action {
                out.push(Step {
                    text: format!("[{act}] = {}", text(v)),
                    action,
                });
            }
        }
    }
}
