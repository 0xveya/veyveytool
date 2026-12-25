//! FromSoftware ezstate (`.esd`) state machines: Dark Souls II keeps its
//! enemy AI in them (`/ezstate/ai333000.esd`) instead of Lua.
//!
//! [`parse`] reads the state groups, states, conditions and commands of the
//! 64-bit (`fsSL`) and 32-bit (`fSSL`) layouts; [`decompile`] turns the
//! condition and argument bytecode into expressions; [`functions`] gives
//! each state group as a flowchart graph the inspector already draws
//! (a state's commands as its lines, its conditions as yes/no branches to
//! the next state).
//!
//! The layout follows SoulsFormats' `ESD` reader (MIT/GPL forks, by
//! TKGP and contributors); the expression opcodes follow ESDLang's
//! descriptions. Function and command ids have no names here: they show as
//! `f1103(…)` and `cmd 1:16(…)`.
mod expr;
mod flowchart;
mod ops;
mod parse;

pub use flowchart::functions;
pub use ops::{Binary, Op, operations};
pub use parse::parse;

use expr::decompile_into;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use veyveytool_arena::{Arena, scratch_small};
use veyveytool_luadec::{Attack, Stmt};

#[derive(Clone, Debug)]
pub struct Command {
    pub bank: i32,
    pub id: i32,
    pub args: Vec<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub struct Condition {
    /// The state it moves to, `None` when only its subconditions decide.
    pub target: Option<i64>,
    pub pass: Vec<Command>,
    pub subconditions: Vec<Condition>,
    pub evaluator: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct State {
    pub id: i64,
    pub conditions: Vec<Condition>,
    pub entry: Vec<Command>,
    pub exit: Vec<Command>,
    pub during: Vec<Command>,
}

#[derive(Clone, Debug)]
pub struct Esd {
    pub name: Option<String>,
    /// State group id -> its states by id.
    pub groups: BTreeMap<i64, BTreeMap<i64, State>>,
}

/// ESD expression bytecode as source text (`f1103(1) >= 3 && f20() == 0`).
pub fn decompile(code: &[u8]) -> String {
    if code.is_empty() {
        return String::new();
    }
    scratch_small(|arena| {
        let mut out = String::with_capacity(code.len().saturating_mul(2).max(16));
        decompile_into(arena, code, &mut out);
        out
    })
}

/// Fast-path integer immediate extraction directly from raw ESD bytecode without
/// parsing the decompiled string back. Returns `Some(val)` when resolved directly,
/// or `None` when a compound expression needs the string fallback.
#[inline]
fn eval_const_u32(code: &[u8]) -> Option<Option<u32>> {
    let &first = code.first()?;
    match first {
        0x00..=0x7F if code.len() == 1 || code.get(1) == Some(&0xA1) => {
            Some(first.checked_sub(64).map(u32::from))
        }
        0x82 if code.len() >= 5 && (code.len() == 5 || code.get(5) == Some(&0xA1)) => {
            let v = i32::from_le_bytes([code[1], code[2], code[3], code[4]]);
            Some(u32::try_from(v).ok())
        }
        0x80 if code.len() >= 5 && (code.len() == 5 || code.get(5) == Some(&0xA1)) => {
            let f = f32::from_le_bytes([code[1], code[2], code[3], code[4]]) as f64;
            if f.fract() == 0.0 && f.abs() < 1e9 {
                Some(u32::try_from(f as i64).ok())
            } else {
                None
            }
        }
        0x81 if code.len() >= 9 && (code.len() == 9 || code.get(9) == Some(&0xA1)) => {
            let f = f64::from_le_bytes([
                code[1], code[2], code[3], code[4], code[5], code[6], code[7], code[8],
            ]);
            if f.fract() == 0.0 && f.abs() < 1e9 {
                Some(u32::try_from(f as i64).ok())
            } else {
                None
            }
        }
        0xA5 | 0xA1 => Some(None),
        _ => None,
    }
}

/// A command as text; numeric arguments that are animation ids the model
/// has (`is_animation`) become attacks the inspector can play.
fn command(arena: &Arena, c: &Command, is_animation: &dyn Fn(u32) -> bool) -> Stmt {
    let mut text = String::with_capacity(24 + c.args.len() * 8);
    // Bank 6 runs another state group like a subroutine.
    if c.bank == 6 {
        let _ = write!(text, "StateGroup_{}(", c.id);
    } else {
        let _ = write!(text, "cmd {}:{}(", c.bank, c.id);
    }
    let mut attacks = Vec::new();
    for (idx, arg) in c.args.iter().enumerate() {
        if idx > 0 {
            text.push_str(", ");
        }
        let arg_start = text.len();
        decompile_into(arena, arg, &mut text);
        let anim_id = match eval_const_u32(arg) {
            Some(v) => v,
            None => {
                let slice = &text[arg_start..];
                if slice.as_bytes().first().is_some_and(u8::is_ascii_digit) {
                    slice.parse::<u32>().ok()
                } else {
                    None
                }
            }
        };
        if let Some(animation) = anim_id
            && is_animation(animation)
        {
            attacks.push(Attack {
                animation,
                goal: format!("cmd {}:{}", c.bank, c.id),
            });
        }
    }
    text.push(')');
    Stmt { text, attacks }
}

#[cfg(test)]
mod tests;
