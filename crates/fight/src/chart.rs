//! Decisions in script order. Pages share tails between branches, so a late
//! override or cooldown is written once and belongs to every path reaching it.
mod chances;
mod condition;
mod index;
mod lua;
mod weights;
use serde::Serialize;
use std::collections::BTreeMap;
pub use weights::{Choice, Weights};

/// Stable within a script. `page` is the index in the decompiler's functions.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
pub struct Id {
    pub page: usize,
    pub block: usize,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Chart {
    pub pages: Vec<Page>,
    pub neutral: Option<usize>,
    pub interrupt: Option<usize>,
    pub acts: BTreeMap<u32, Act>,
    pub openers: Vec<Id>,
    /// HP, form and effect gates, including the branches that change weights.
    pub phases: Vec<Id>,
    pub signals: Vec<Signal>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Act {
    pub page: Option<usize>,
    pub animations: Vec<u32>,
    pub defaults: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Signal {
    pub name: String,
    pub effect: Option<i64>,
    pub at: Id,
    pub animations: Vec<u32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Page {
    pub function: String,
    pub line: i32,
    pub entry: usize,
    /// Original block numbers, in source order. Short-circuit tests may share a block.
    pub blocks: BTreeMap<usize, Block>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Block {
    pub id: Id,
    /// Instruction range, end exclusive.
    pub start: usize,
    pub end: usize,
    pub steps: Vec<Step>,
    pub exit: Exit,
}

#[derive(Clone, Debug, Serialize)]
pub enum Exit {
    Return,
    Goto(usize),
    Branch {
        condition: Condition,
        yes: usize,
        no: usize,
        /// Original tests (instruction, expression), before grouping.
        tests: Vec<(usize, String)>,
    },
}

#[derive(Clone, Debug, Serialize)]
pub struct Step {
    pub text: String,
    pub action: Action,
}

#[derive(Clone, Debug, Serialize)]
pub enum Action {
    Weight {
        act: u32,
        value: String,
    },
    Cooldown {
        act: u32,
        /// The act whose weight is read (sometimes different from the destination).
        input: u32,
        animation: u32,
        seconds: String,
        during: String,
    },
    Register {
        act: u32,
        function: String,
    },
    Default {
        act: u32,
        args: Vec<String>,
    },
    Pick,
    Act(u32),
    /// Arguments after the goal name, starting with the duration.
    Goal {
        goal: String,
        animation: Option<u32>,
        args: Vec<String>,
    },
    Approach {
        function: String,
        args: Vec<String>,
    },
    SetCounter {
        key: String,
        value: String,
    },
    SetTimer {
        key: String,
        value: String,
    },
    Observe {
        who: String,
        effect: i64,
    },
    Other,
}

/// Bounds and arguments can themselves be expressions, e.g. a distance
/// plus the character's hit radius. Never substitute a guessed radius.
#[derive(Clone, Debug, Serialize)]
pub enum Condition {
    All(Vec<Condition>),
    Any(Vec<Condition>),
    Not(Box<Condition>),
    Distance {
        who: String,
        op: String,
        value: String,
    },
    Angle {
        who: String,
        target: String,
        dir: String,
        width: String,
        start: Option<u16>,
        extra: Option<String>,
        min: Option<Box<str>>,
        max: Option<String>,
    },
    HpShare {
        who: String,
        op: String,
        value: String,
    },
    HasEffect {
        who: String,
        id: i64,
    },
    Cooldown {
        animation: u32,
        remaining: bool,
        op: String,
        value: String,
    },
    Counter {
        key: String,
        op: String,
        value: String,
    },
    Random {
        roll: String,
        op: String,
        value: String,
        percent: f64,
    },
    Space {
        who: String,
        dir: String,
        distance: String,
    },
    EventRequest {
        op: String,
        value: String,
    },
    Interrupt(String),
    Activated(i64),
    Other(String),
}

impl Chart {
    pub fn block(&self, id: Id) -> Option<&Block> {
        self.pages.get(id.page)?.blocks.get(&id.block)
    }
}

#[cfg(test)]
mod tests;
