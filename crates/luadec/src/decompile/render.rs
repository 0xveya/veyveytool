use super::*;
use std::fmt::Write as _;

const INDENT: &str = "                                                                ";

enum EmitLine<'a> {
    Ref(&'a str),
    Owned(String),
}

impl EmitLine<'_> {
    #[inline(always)]
    fn as_str(&self) -> &str {
        match self {
            Self::Ref(s) => s,
            Self::Owned(s) => s.as_str(),
        }
    }
}

#[inline]
fn push_indent(out: &mut String, depth: usize) {
    let mut spaces = depth * 4;
    while spaces > INDENT.len() {
        out.push_str(INDENT);
        spaces -= INDENT.len();
    }
    out.push_str(&INDENT[..spaces]);
}

impl Graph {
    #[inline]
    fn successors_inline(&self, id: usize) -> SmallSucc<(usize, &'static str)> {
        match &self.blocks[id].exit {
            Exit::Return => SmallSucc::empty(),
            Exit::Goto(t) => SmallSucc::one((*t, "")),
            Exit::Branch { yes, no, .. } => SmallSucc::two((*yes, "yes"), (*no, "no")),
        }
    }

    pub fn successors(&self, id: usize) -> Vec<(usize, &'static str)> {
        self.successors_inline(id).as_slice().to_vec()
    }

    #[inline]
    pub fn is_back(&self, from: usize, to: usize) -> bool {
        self.blocks[to].start <= self.blocks[from].start
    }

    pub fn edges(&self) -> Vec<Edge> {
        let mut out = Vec::with_capacity(self.blocks.len() * 2);
        for from in 0..self.blocks.len() {
            for &(to, label) in self.successors_inline(from).as_slice() {
                out.push(Edge {
                    from,
                    to,
                    label,
                    back: self.is_back(from, to),
                });
            }
        }
        out
    }

    fn mark_reachable(&self, arena: &Arena, seen: &mut [bool]) {
        let n = seen.len();
        let mut stack = arena.vec_with_capacity(n.min(64));
        stack.push(0usize);
        while let Some(id) = stack.pop() {
            if id >= n || seen[id] {
                continue;
            }
            seen[id] = true;
            for &(t, _) in self.successors_inline(id).as_slice() {
                stack.push(t);
            }
        }
    }

    /// The blocks that the instructions `code` are in, such as those behind a
    /// line of the script's text.
    pub fn blocks_at(&self, code: &std::ops::Range<usize>) -> Vec<usize> {
        (self.blocks.iter())
            .filter(|block| block.start < code.end && code.start < block.end)
            .map(|block| block.id)
            .collect()
    }

    /// Blocks reachable from the entry (the compiler leaves an implicit
    /// `return` after explicit ones that nothing jumps to).
    pub fn reachable(&self) -> Vec<bool> {
        let mut seen = vec![false; self.blocks.len()];
        veyveytool_arena::scratch_small(|arena| self.mark_reachable(arena, &mut seen));
        seen
    }

    /// Where a block stands in the code. Ids needn't follow it: a state
    /// machine numbers its states before its conditions.
    #[inline]
    fn position(&self, id: usize) -> (usize, usize) {
        (self.blocks[id].start, id)
    }

    /// Every id by [`Self::position`], so forward edges only lead further on.
    fn in_order<'a>(&self, arena: &'a Arena) -> &'a [usize] {
        let ids = arena.alloc_slice_fill(0usize, self.blocks.len());
        for (id, slot) in ids.iter_mut().enumerate() {
            *slot = id;
        }
        if !ids.is_sorted_by_key(|&id| self.position(id)) {
            ids.sort_unstable_by_key(|&id| self.position(id));
        }
        ids
    }

    /// (column, row) for each block: rows are the longest forward path from
    /// the entry, columns order blocks within a row by their position in the code.
    /// Unreachable blocks share row 0 after the reachable ones.
    pub fn layout(&self) -> Vec<(usize, usize)> {
        let n = self.blocks.len();
        veyveytool_arena::scratch_small(|arena| {
            let mut reachable = veyveytool_arena::filled(arena, false, n);
            self.mark_reachable(arena, &mut reachable);
            let order = self.in_order(arena);
            let row = arena.alloc_slice_zeroed::<usize>(n);
            let mut max_row = 0usize;
            for &id in order {
                if !reachable[id] {
                    continue;
                }
                let next_r = row[id] + 1;
                for &(to, _) in self.successors_inline(id).as_slice() {
                    if !self.is_back(id, to) && next_r > row[to] {
                        row[to] = next_r;
                        max_row = max_row.max(next_r);
                    }
                }
            }
            let used = arena.alloc_slice_zeroed::<usize>(max_row + 1);
            let mut out = vec![(0usize, 0usize); n];
            for reached in [true, false] {
                for &id in order.iter().filter(|&&id| reachable[id] == reached) {
                    let r = row[id];
                    out[id] = (used[r], r);
                    used[r] += 1;
                }
            }
            out
        })
    }

    /// Immediate post-dominator over forward edges (`None` = function exit).
    /// Every forward edge leads to a later position, so one pass from the last
    /// block to the first with Cooper-Harvey-Kennedy pointer intersection
    /// computes exact `ipdom`.
    fn ipdom_in<'a>(&self, arena: &'a Arena) -> ArenaVec<'a, Option<usize>> {
        let n = self.blocks.len();
        let mut ipdom = veyveytool_arena::filled(arena, None::<usize>, n);
        let intersect = |ipdom: &[Option<usize>], mut a: usize, mut b: usize| {
            while a != b {
                if self.position(a) < self.position(b) {
                    a = ipdom[a]?;
                } else {
                    b = ipdom[b]?;
                }
            }
            Some(a)
        };
        for &id in self.in_order(arena).iter().rev() {
            let mut dom: Option<usize> = None;
            let mut has_succ = false;
            for &(to, _) in self.successors_inline(id).as_slice() {
                if self.is_back(id, to) {
                    continue;
                }
                if !has_succ {
                    dom = Some(to);
                    has_succ = true;
                } else if let Some(cur) = dom {
                    dom = intersect(&ipdom, cur, to);
                }
            }
            ipdom[id] = dom;
        }
        ipdom
    }

    /// Readable pseudo-Lua. Structured `if`/`else` where the graph allows,
    /// labels and `goto` for loops and anything irreducible.
    pub fn source(&self) -> String {
        let mut text = String::new();
        self.write_source_into(&mut text, 0);
        text
    }

    /// Append readable pseudo-Lua directly into `text` with `base_indent` extra
    /// indentation levels, avoiding per-statement String clones and double copies.
    pub fn write_source_into(&self, text: &mut String, base_indent: usize) {
        if self.blocks.is_empty() {
            return;
        }
        veyveytool_arena::scratch_small(|arena| {
            let mut writer = Structurer::new(self, arena);
            writer.walk(0, None, base_indent);
            // Anything unreachable from the structure walk (rare) goes last.
            for (id, block) in self.blocks.iter().enumerate() {
                if writer.emitted[id] == 0
                    && !(block.stmts.is_empty() && matches!(block.exit, Exit::Return))
                {
                    writer.labels[id] = 1;
                    writer.walk(id, None, base_indent);
                }
            }
            writer.write_into(text, arena);
        })
    }
}

/// As deep as Lua's own compiler lets blocks nest. What branches deeper is
/// written with `goto`.
const MAX_DEPTH: usize = 200;

/// Turns the graph into indented lines, noting which blocks need a label.
struct Structurer<'g, 'a> {
    graph: &'g Graph,
    ipdom: ArenaVec<'a, Option<usize>>,
    /// How many edges enter each block.
    preds: &'a [usize],
    lines: ArenaVec<'a, (usize, EmitLine<'g>)>,
    emitted: &'a mut [u8],
    /// Blocks some `goto` names.
    labels: &'a mut [u8],
    /// The line and indentation each emitted block starts at.
    starts: ArenaVec<'a, Option<(usize, usize)>>,
}

impl<'g, 'a> Structurer<'g, 'a> {
    fn new(graph: &'g Graph, arena: &'a Arena) -> Self {
        let n = graph.blocks.len();
        let ipdom = graph.ipdom_in(arena);
        let preds = arena.alloc_slice_zeroed::<usize>(n);
        for from in 0..n {
            for &(to, _) in graph.successors_inline(from).as_slice() {
                preds[to] += 1;
            }
        }
        Self {
            graph,
            ipdom,
            preds,
            lines: arena.vec_with_capacity(n * 3),
            emitted: arena.alloc_slice_zeroed::<u8>(n),
            labels: arena.alloc_slice_zeroed::<u8>(n),
            starts: veyveytool_arena::filled(arena, None, n),
        }
    }

    fn line(&mut self, depth: usize, text: String) {
        self.lines.push((depth, EmitLine::Owned(text)));
    }

    fn keyword(&mut self, depth: usize, text: &'static str) {
        self.lines.push((depth, EmitLine::Ref(text)));
    }

    fn begin(&mut self, id: usize, depth: usize) {
        self.emitted[id] = 1;
        self.starts[id] = Some((self.lines.len(), depth));
    }

    /// Emit blocks from `first` until `stop`, the function's end or a `goto`.
    fn walk(&mut self, first: usize, stop: Option<usize>, depth: usize) {
        let graph = self.graph;
        let mut current = Some(first);
        while let Some(id) = current {
            if Some(id) == stop {
                return;
            }
            if self.emitted[id] != 0 {
                self.labels[id] = 1;
                self.line(depth, format!("goto L{id}"));
                return;
            }
            self.begin(id, depth);
            let block = &graph.blocks[id];
            for stmt in &block.stmts {
                self.lines.push((depth, EmitLine::Ref(&stmt.text)));
            }
            current = match &block.exit {
                Exit::Return => return,
                Exit::Goto(t) if graph.is_back(id, *t) => {
                    self.labels[*t] = 1;
                    self.line(depth, format!("goto L{t}"));
                    return;
                }
                Exit::Goto(t) => Some(*t),
                Exit::Branch { cond, yes, no } => {
                    if graph.is_back(id, *yes) || graph.is_back(id, *no) {
                        Some(self.loop_footer(id, cond, *yes, *no, depth))
                    } else if depth >= MAX_DEPTH {
                        self.labels[*yes] = 1;
                        self.line(depth, format!("if {cond} then goto L{yes} end"));
                        Some(*no)
                    } else {
                        self.if_else(id, cond, *yes, *no, depth);
                        self.ipdom[id]
                    }
                }
            };
        }
    }

    /// The end of a for/repeat loop: jump back while it holds. Returns the
    /// block after the loop.
    fn loop_footer(&mut self, id: usize, cond: &str, yes: usize, no: usize, depth: usize) -> usize {
        let (back, after, line) = if self.graph.is_back(id, yes) {
            (yes, no, format!("if {cond} then goto L{yes} end"))
        } else {
            (no, yes, format!("if not ({cond}) then goto L{no} end"))
        };
        self.labels[back] = 1;
        self.line(depth, line);
        after
    }

    /// Both arms of a forward branch, up to where they join again.
    fn if_else(&mut self, id: usize, cond: &str, yes: usize, no: usize, depth: usize) {
        let join = self.ipdom[id];
        if Some(yes) == join {
            self.line(depth, format!("if not ({cond}) then"));
            self.walk(no, join, depth + 1);
        } else {
            self.line(depth, format!("if {cond} then"));
            self.walk(yes, join, depth + 1);
            self.else_arms(no, join, depth);
        }
        self.keyword(depth, "end");
    }

    /// `else if` with nothing else in between reads as `elseif`.
    fn else_arms(&mut self, mut no: usize, join: Option<usize>, depth: usize) {
        while Some(no) != join {
            let Some((cond, yes, other)) = self.elseif(no, join) else {
                self.keyword(depth, "else");
                self.walk(no, join, depth + 1);
                return;
            };
            self.begin(no, depth);
            self.line(depth, format!("elseif {cond} then"));
            self.walk(yes, join, depth + 1);
            no = other;
        }
    }

    /// The condition and arms of `id` if it is only a test that joins at the
    /// same place as the `if` before it.
    fn elseif(&self, id: usize, join: Option<usize>) -> Option<(&'g str, usize, usize)> {
        let graph = self.graph;
        let block = &graph.blocks[id];
        let Exit::Branch { cond, yes, no } = &block.exit else {
            return None;
        };
        (block.stmts.is_empty()
            && self.preds[id] == 1
            && self.emitted[id] == 0
            && self.ipdom[id] == join
            && Some(*yes) != join
            && !graph.is_back(id, *yes)
            && !graph.is_back(id, *no))
        .then_some((cond.as_str(), *yes, *no))
    }

    fn write_into(self, text: &mut String, arena: &Arena) {
        let mut inserts: ArenaVec<'_, (usize, usize, usize)> = arena.vec();
        for (label, &flag) in self.labels.iter().enumerate() {
            if flag != 0
                && let Some((at, depth)) = self.starts[label]
            {
                inserts.push((at, depth, label));
            }
        }
        // Labels sharing a line go in ascending block order.
        inserts.sort_by_key(|&(at, _, label)| (at, label));

        let est_bytes: usize = self
            .lines
            .iter()
            .map(|(d, l)| d * 4 + l.as_str().len() + 1)
            .sum::<usize>()
            + inserts.len() * 16;
        text.reserve(est_bytes);
        let mut inserts = inserts.iter().peekable();
        for (index, (depth, line)) in self.lines.iter().enumerate() {
            while let Some(&(_, depth, label)) = inserts.next_if(|insert| insert.0 == index) {
                push_label(text, depth, label);
            }
            push_indent(text, *depth);
            text.push_str(line.as_str());
            text.push('\n');
        }
        for &(_, depth, label) in inserts {
            push_label(text, depth, label);
        }
    }
}

fn push_label(text: &mut String, depth: usize, label: usize) {
    push_indent(text, depth);
    let _ = writeln!(text, "::L{label}::");
}

#[cfg(test)]
mod tests;
