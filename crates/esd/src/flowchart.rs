//! State groups as flowcharts.
use crate::expr::{ArenaUtf8, decompile_into};
use crate::{Command, Condition, Esd, State, command};
use std::collections::BTreeMap;
use veyveytool_arena::{Arena, ArenaVec, scratch_parser};
use veyveytool_luadec::{Block, Exit, FunctionView, Graph, Stmt};

/// Every state group as a flowchart: one block per state (its entry, while
/// and exit commands), its conditions as a chain of yes/no checks that lead
/// to the next state, and "stay" when none passes.
pub fn functions(esd: &Esd, is_animation: &dyn Fn(u32) -> bool) -> Vec<FunctionView> {
    scratch_parser(|arena| {
        let mut chart = Flowchart::new(arena, is_animation);
        let mut out = Vec::with_capacity(esd.groups.len());
        for (group, states) in &esd.groups {
            let blocks = chart.blocks(states);
            let attacks = blocks
                .iter()
                .flat_map(|b| b.stmts.iter().flat_map(|s| s.attacks.iter().cloned()))
                .collect();
            out.push(FunctionView {
                name: format!("StateGroup_{group}"),
                params: Vec::new(),
                line: 0,
                depth: 1,
                graph: Graph { blocks },
                attacks,
            });
        }
        out
    })
}

/// Builds one state group after another, reusing its buffers.
struct Flowchart<'e, 'a, 'f> {
    arena: &'a Arena,
    is_animation: &'f dyn Fn(u32) -> bool,
    blocks: Vec<Block>,
    /// Ascending; a state's position is also the id of its block.
    state_ids: ArenaVec<'a, i64>,
    /// The checks from the state down to the condition being visited.
    check: ArenaUtf8<'a>,
    /// The commands those conditions run when they pass.
    passes: ArenaVec<'a, &'e Command>,
    evaluator: ArenaUtf8<'a>,
    queue: ArenaVec<'a, usize>,
}

impl<'e, 'a, 'f> Flowchart<'e, 'a, 'f> {
    fn new(arena: &'a Arena, is_animation: &'f dyn Fn(u32) -> bool) -> Self {
        Self {
            arena,
            is_animation,
            blocks: Vec::new(),
            state_ids: arena.vec(),
            check: ArenaUtf8::with_capacity(256, arena),
            passes: arena.vec(),
            evaluator: ArenaUtf8::with_capacity(128, arena),
            queue: arena.vec(),
        }
    }

    fn blocks(&mut self, states: &'e BTreeMap<i64, State>) -> Vec<Block> {
        self.blocks = Vec::with_capacity(states.len() * 3);
        self.state_ids.clear();
        self.state_ids.extend(states.keys().copied());
        for (id, state) in states {
            let stmts = self.state_lines(*id, state);
            self.push(stmts, Exit::Return);
        }
        for (block, state) in states.values().enumerate() {
            self.check.clear();
            self.passes.clear();
            let mut previous = None;
            for condition in &state.conditions {
                self.add_checks(condition, block, &mut previous);
            }
        }
        self.number_blocks();
        std::mem::take(&mut self.blocks)
    }

    fn push(&mut self, stmts: Vec<Stmt>, exit: Exit) -> usize {
        let id = self.blocks.len();
        self.blocks.push(Block {
            id,
            start: 0,
            end: 0,
            stmts,
            exit,
        });
        id
    }

    fn state_lines(&self, id: i64, state: &State) -> Vec<Stmt> {
        let sections = [
            ("on entry", &state.entry),
            ("while in it", &state.during),
            ("on exit", &state.exit),
        ];
        let lines = |list: &Vec<Command>| usize::from(!list.is_empty()) + list.len();
        let mut stmts =
            Vec::with_capacity(1 + sections.iter().map(|(_, list)| lines(list)).sum::<usize>());
        let comment = |text: String| Stmt {
            text,
            attacks: Vec::new(),
        };
        stmts.push(comment(format!("-- state {id}")));
        for (label, list) in sections {
            if !list.is_empty() {
                stmts.push(comment(format!("-- {label}")));
                stmts.extend(
                    list.iter()
                        .map(|c| command(self.arena, c, self.is_animation)),
                );
            }
        }
        stmts
    }

    /// Chain a check for `condition` and each one below it after `previous`,
    /// the last check of the state in block `state`.
    fn add_checks(&mut self, condition: &'e Condition, state: usize, previous: &mut Option<usize>) {
        let check_len = self.check.len();
        let passes_len = self.passes.len();

        self.evaluator.clear();
        decompile_into(self.arena, &condition.evaluator, &mut self.evaluator);
        let text = self.evaluator.as_str();
        if !text.is_empty() && text != "1" {
            if !self.check.is_empty() {
                self.check.push_str(" && ");
            }
            self.check.push_str(text);
        }
        self.passes.extend(condition.pass.iter());

        if condition.subconditions.is_empty() || condition.target.is_some() {
            let yes = self.target_block(condition.target);
            let cond = if self.check.is_empty() {
                "true".to_owned()
            } else {
                self.check.as_str().to_owned()
            };
            let check = self.push(
                Vec::new(),
                Exit::Branch {
                    cond,
                    yes,
                    no: state,
                },
            );
            match previous.replace(check) {
                None => self.blocks[state].exit = Exit::Goto(check),
                Some(p) => {
                    if let Exit::Branch { no, .. } = &mut self.blocks[p].exit {
                        *no = check;
                    }
                }
            }
        }
        for sub in &condition.subconditions {
            self.add_checks(sub, state, previous);
        }

        self.passes.truncate(passes_len);
        self.check.truncate(check_len);
    }

    /// Where a passing condition leads: straight to the state, or through a
    /// block with the commands it runs on the way.
    fn target_block(&mut self, target: Option<i64>) -> usize {
        let state = target.and_then(|t| self.state_ids.binary_search(&t).ok());
        if let Some(state) = state
            && self.passes.is_empty()
        {
            return state;
        }
        let stmts = self
            .passes
            .iter()
            .map(|c| command(self.arena, c, self.is_animation))
            .collect();
        self.push(stmts, state.map_or(Exit::Return, Exit::Goto))
    }

    /// The flowchart orders blocks (and tells loops from forward edges) by
    /// `start`: number them in breadth-first order from the entry, and the
    /// ones it never reaches after that.
    fn number_blocks(&mut self) {
        let order = self.arena.alloc_slice_fill(usize::MAX, self.blocks.len());
        self.queue.clear();
        self.queue.push(0);
        let mut head = 0usize;
        let mut next = 0usize;
        while head < self.queue.len() {
            let b = self.queue[head];
            head += 1;
            if b >= self.blocks.len() || order[b] != usize::MAX {
                continue;
            }
            order[b] = next;
            next += 1;
            match &self.blocks[b].exit {
                Exit::Goto(t) => self.queue.push(*t),
                Exit::Branch { yes, no, .. } => {
                    self.queue.push(*yes);
                    self.queue.push(*no);
                }
                Exit::Return => {}
            }
        }
        for (b, block) in self.blocks.iter_mut().enumerate() {
            let position = if order[b] == usize::MAX {
                next + b
            } else {
                order[b]
            };
            block.start = position;
            block.end = position;
        }
    }
}

#[cfg(test)]
mod tests;
