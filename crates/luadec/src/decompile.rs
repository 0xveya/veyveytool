//! Symbolic decompilation of Lua 5.0 functions into a control-flow graph,
//! plus a goto-tolerant structurer that turns the graph into pseudo-Lua.
use crate::chunk::{Chunk, Constant, Function, Layout};
use crate::lua::lift::Code;
use crate::lua::live::Live;
use crate::op::{Decoder, Op};
use crate::simd::{self, CompactIns};
use anyhow::Result;
use serde::Serialize;
use std::collections::HashMap;
use veyveytool_arena::{Arena, ArenaHashMap, ArenaVec};
use veyveytool_formats::budget::Budget;

/// The text one chunk may turn into. A register that is added to itself doubles
/// its expression, so a few instructions could write gigabytes. The scripts of
/// the games stay far below this.
const MAX_TEXT: usize = 128 << 20;

/// An attack the AI can queue: the animation it plays and the goal used.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Attack {
    /// Animation id relative to the character, e.g. 3000 for `a00_3000`.
    pub animation: u32,
    pub goal: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Stmt {
    pub text: String,
    /// Animations this statement plays or queues.
    pub attacks: Vec<Attack>,
}

#[derive(Clone, Debug, Serialize)]
pub enum Exit {
    Return,
    Goto(usize),
    /// `cond` is the source-level condition: true runs `yes`.
    Branch {
        cond: String,
        yes: usize,
        no: usize,
    },
}

#[derive(Clone, Debug, Serialize)]
pub struct Block {
    pub id: usize,
    pub start: usize,
    pub end: usize,
    pub stmts: Vec<Stmt>,
    pub exit: Exit,
}

#[derive(Clone, Debug, Serialize)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub label: &'static str,
    /// Jumps backwards (a loop).
    pub back: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Graph {
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, Serialize)]
pub struct FunctionView {
    /// Assigned name (`Foo_Activate`, `Goal.Update`) or `function@<line>`.
    pub name: String,
    pub params: Vec<String>,
    pub line: i32,
    /// Nesting depth (0 = main chunk).
    pub depth: usize,
    pub graph: Graph,
    pub attacks: Vec<Attack>,
}

impl FunctionView {
    /// Append pseudo-Lua for the whole function directly into `out`.
    pub fn write_source_into(&self, out: &mut String) {
        if self.depth == 0 {
            self.graph.write_source_into(out, 0);
            return;
        }
        out.push_str("function ");
        out.push_str(&self.name);
        out.push('(');
        for (i, param) in self.params.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(param);
        }
        out.push_str(")\n");
        self.graph.write_source_into(out, 1);
        out.push_str("end\n");
    }

    /// Pseudo-Lua for the whole function.
    pub fn source(&self) -> String {
        let mut out = String::with_capacity(self.graph.blocks.len() * 64 + 64);
        self.write_source_into(&mut out);
        out
    }
}

/// Zero-allocation stack array for 0..=2 CFG successors.
#[derive(Clone, Copy)]
struct SmallSucc<T: Copy> {
    items: [T; 2],
    len: u8,
}

impl<T: Copy + Default> SmallSucc<T> {
    #[inline(always)]
    fn empty() -> Self {
        Self {
            items: [T::default(); 2],
            len: 0,
        }
    }
    #[inline(always)]
    fn one(a: T) -> Self {
        Self {
            items: [a, T::default()],
            len: 1,
        }
    }
    #[inline(always)]
    fn two(a: T, b: T) -> Self {
        Self {
            items: [a, b],
            len: 2,
        }
    }
    #[inline(always)]
    fn as_slice(&self) -> &[T] {
        &self.items[..self.len as usize]
    }
}

/// Decompile every function in `chunk`, depth first, main chunk first.
pub fn all(chunk: &Chunk) -> Result<Vec<FunctionView>> {
    let decoder = Decoder::new(&chunk.layout);
    let mut out = Vec::new();
    let text = Budget::new(MAX_TEXT);
    walk(
        &chunk.main,
        (&chunk.layout, decoder),
        &text,
        "main chunk".into(),
        0,
        &mut out,
    )?;
    Ok(out)
}

fn walk(
    f: &Function,
    (layout, decoder): (&Layout, Decoder),
    text: &Budget,
    name: String,
    depth: usize,
    out: &mut Vec<FunctionView>,
) -> Result<()> {
    let (graph, names) = veyveytool_arena::scratch_parser(|arena| {
        let ctx = Ctx::new(f, layout, decoder, arena);
        ctx.graph(text, arena)
    })?;
    let mut attacks = Vec::new();
    veyveytool_arena::scratch_small(|arena| {
        let mut seen = arena.set::<(&str, u32)>();
        for b in &graph.blocks {
            for s in &b.stmts {
                for a in &s.attacks {
                    if seen.insert((a.goal.as_str(), a.animation)) {
                        attacks.push(a.clone());
                    }
                }
            }
        }
    });
    out.push(FunctionView {
        name,
        params: params(f),
        line: f.line,
        depth,
        graph,
        attacks,
    });
    for (i, child) in f.functions.iter().enumerate() {
        let name = names
            .get(&i)
            .cloned()
            .unwrap_or_else(|| format!("function@{}", child.line));
        walk(child, (layout, decoder), text, name, depth + 1, out)?;
    }
    Ok(())
}

fn params(f: &Function) -> Vec<String> {
    let mut names: Vec<String> = Vec::with_capacity(f.params as usize + usize::from(f.vararg));
    names.extend(
        f.locals
            .iter()
            .filter(|l| l.start == 0)
            .take(f.params as usize)
            .map(|l| l.name.clone()),
    );
    while names.len() < f.params as usize {
        names.push(format!("arg{}", names.len()));
    }
    if f.vararg {
        names.push("...".into());
    }
    names
}

struct Ctx<'a, 'arena> {
    f: &'a Function,
    ins: ArenaVec<'arena, CompactIns>,
    flow_bits: &'arena [u64],
    /// The same instructions, and which registers are read after each.
    code: Code<'a>,
    live: Live,
    locals_sorted: bool,
    /// `arg0..` for parameters when debug names were stripped (DS3, ER).
    stripped: Vec<String>,
}

mod context;
pub(crate) use context::is_ident;
use context::looks_numeric;

mod sim;

/// Animations a statement plays: the animation argument of
/// `goal:AddSubGoal(GOAL_COMMON_Attack, 10, 3000, ...)`, and attack-range ids
/// (3000-9999) passed to helpers such as `Approach_and_Attack_Act` or listed
/// in act tables, with locals like `AttID = 3005` resolved.
fn attacks_of_in(text: &str, values: &ArenaHashMap<'_, String, f64>, arena: &Arena) -> Vec<Attack> {
    if !simd::contains_paren_or_brace(text.as_bytes()) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut args = arena.vec::<&str>();
    let resolve = |arg: &str| -> Option<u32> {
        let arg = arg.trim();
        let value = if looks_numeric(arg) {
            arg.parse::<f64>().ok()
        } else {
            None
        }
        .or_else(|| values.get(arg).copied())?;
        (value.fract() == 0.0 && (0.0..1e9).contains(&value)).then_some(value as u32)
    };
    let mut rest = text;
    while let Some(open) = rest.find(['(', '{']) {
        let is_brace = rest.as_bytes()[open] == b'{';
        let callee = rest[..open]
            .rsplit([' ', '=', '(', ',', '{'])
            .next()
            .unwrap_or("");
        let name = callee.rsplit([':', '.']).next().unwrap_or("");
        let sub_goal = matches!(
            name,
            "AddSubGoal" | "AddSubGoal_Front" | "AddFinallySubGoal" | "AddTopGoal"
        );
        let is_attack_call = is_brace
            || name.contains("Attack")
            || (name.starts_with("Att") && !name.starts_with("Attr"));
        if sub_goal || is_attack_call {
            let close = simd::find_matching_bracket(&rest.as_bytes()[open..])
                .map_or(rest.len(), |c| open + c);
            let inner = &rest[open + 1..close.min(rest.len())];
            args.clear();
            simd::split_args_into(inner, &mut args);
            if sub_goal {
                if let (Some(&goal), Some(anim)) =
                    (args.first(), args.get(2).and_then(|a| resolve(a)))
                    && anim >= 100
                {
                    out.push(Attack {
                        animation: anim,
                        goal: goal.trim().to_owned(),
                    });
                }
            } else {
                for &arg in &args {
                    if let Some(anim) = resolve(arg).filter(|a| (3000..10_000).contains(a)) {
                        let goal = if name.is_empty() {
                            "act table".to_owned()
                        } else {
                            name.to_owned()
                        };
                        out.push(Attack {
                            animation: anim,
                            goal,
                        });
                    }
                }
            }
        }
        rest = &rest[open + 1..];
    }
    out.dedup();
    out
}

mod render;
