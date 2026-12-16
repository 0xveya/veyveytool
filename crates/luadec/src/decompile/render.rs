use super::*;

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

    /// Blocks reachable from the entry (the compiler leaves an implicit
    /// `return` after explicit ones that nothing jumps to).
    pub fn reachable(&self) -> Vec<bool> {
        let n = self.blocks.len();
        let mut seen = vec![false; n];
        veyveytool_arena::scratch_small(|arena| {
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
        });
        seen
    }

    /// (column, row) for each block: rows are the longest forward path from
    /// the entry, columns order blocks within a row by bytecode position.
    /// Unreachable blocks share row 0 after the reachable ones.
    pub fn layout(&self) -> Vec<(usize, usize)> {
        let n = self.blocks.len();
        let reachable = self.reachable();
        veyveytool_arena::scratch_small(|arena| {
            let row = arena.alloc_slice_zeroed::<usize>(n);
            let mut max_row = 0usize;
            for (id, &is_reach) in reachable.iter().enumerate() {
                if !is_reach {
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
            for (id, &is_reach) in reachable.iter().enumerate() {
                if is_reach {
                    let r = row[id];
                    out[id] = (used[r], r);
                    used[r] += 1;
                }
            }
            for (id, &is_reach) in reachable.iter().enumerate() {
                if !is_reach {
                    let r = row[id];
                    out[id] = (used[r], r);
                    used[r] += 1;
                }
            }
            out
        })
    }

    /// Immediate post-dominator over forward edges (`None` = function exit).
    /// Because every forward edge satisfies `to > id`, one reverse pass with
    /// Cooper-Harvey-Kennedy pointer intersection computes exact `ipdom` in O(E).
    fn ipdom_in<'a>(&self, arena: &'a Arena) -> ArenaVec<'a, Option<usize>> {
        let n = self.blocks.len();
        let mut ipdom = veyveytool_arena::filled(arena, None::<usize>, n);
        #[inline]
        fn intersect(ipdom: &[Option<usize>], mut a: usize, mut b: usize) -> Option<usize> {
            while a != b {
                while a < b {
                    a = ipdom[a]?;
                }
                while b < a {
                    b = ipdom[b]?;
                }
            }
            Some(a)
        }
        for id in (0..n).rev() {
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
        let n = self.blocks.len();
        veyveytool_arena::scratch_small(|arena| {
            let ipdom = self.ipdom_in(arena);
            let preds = arena.alloc_slice_zeroed::<usize>(n);
            for from in 0..n {
                for &(to, _) in self.successors_inline(from).as_slice() {
                    preds[to] += 1;
                }
            }
            let mut out: ArenaVec<'_, (usize, EmitLine<'_>)> = arena.vec_with_capacity(n * 3);
            let emitted = arena.alloc_slice_zeroed::<u8>(n);
            let labels = arena.alloc_slice_zeroed::<u8>(n);
            let mut starts = veyveytool_arena::filled(arena, None::<(usize, usize)>, n);
            self.emit(
                0,
                None,
                base_indent,
                &ipdom,
                preds,
                &mut out,
                emitted,
                labels,
                &mut starts,
            );
            // Anything unreachable from the structure walk (rare) goes last.
            for id in 0..n {
                let block = &self.blocks[id];
                if emitted[id] == 0
                    && !(block.stmts.is_empty() && matches!(block.exit, Exit::Return))
                {
                    labels[id] = 1;
                    self.emit(
                        id,
                        None,
                        base_indent,
                        &ipdom,
                        preds,
                        &mut out,
                        emitted,
                        labels,
                        &mut starts,
                    );
                }
            }
            let mut inserts: ArenaVec<'_, (usize, usize, usize)> = arena.vec();
            for (l, &flag) in labels.iter().enumerate() {
                if flag != 0
                    && let Some((at, depth)) = starts[l]
                {
                    inserts.push((at, depth, l));
                }
            }
            // Match exact original label ordering when multiple labels target the same line:
            // original iterated BTreeSet ascending, reverse-sorted by `at` stably, and inserted
            // into `out`, which places lower label IDs first at identical `at`.
            inserts.sort_by_key(|&(at, _, l)| (at, l));

            let est_bytes: usize = out
                .iter()
                .map(|(d, l)| d * 4 + l.as_str().len() + 1)
                .sum::<usize>()
                + inserts.len() * 16;
            text.reserve(est_bytes);
            let mut ins_idx = 0usize;
            for (line_idx, (depth, line)) in out.iter().enumerate() {
                while ins_idx < inserts.len() && inserts[ins_idx].0 == line_idx {
                    let (_, ldepth, label) = inserts[ins_idx];
                    push_indent(text, ldepth);
                    let _ = writeln!(text, "::L{label}::");
                    ins_idx += 1;
                }
                push_indent(text, *depth);
                text.push_str(line.as_str());
                text.push('\n');
            }
            while ins_idx < inserts.len() {
                let (_, ldepth, label) = inserts[ins_idx];
                push_indent(text, ldepth);
                let _ = writeln!(text, "::L{label}::");
                ins_idx += 1;
            }
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn emit<'a>(
        &'a self,
        first: usize,
        stop: Option<usize>,
        depth: usize,
        ipdom: &[Option<usize>],
        preds: &[usize],
        out: &mut ArenaVec<'_, (usize, EmitLine<'a>)>,
        emitted: &mut [u8],
        labels: &mut [u8],
        starts: &mut [Option<(usize, usize)>],
    ) {
        let mut current = Some(first);
        while let Some(id) = current {
            if Some(id) == stop {
                return;
            }
            if emitted[id] != 0 {
                labels[id] = 1;
                out.push((depth, EmitLine::Owned(format!("goto L{id}"))));
                return;
            }
            emitted[id] = 1;
            starts[id] = Some((out.len(), depth));
            let block = &self.blocks[id];
            for stmt in &block.stmts {
                out.push((depth, EmitLine::Ref(stmt.text.as_str())));
            }
            match &block.exit {
                Exit::Return => return,
                Exit::Goto(t) => {
                    if self.is_back(id, *t) {
                        labels[*t] = 1;
                        out.push((depth, EmitLine::Owned(format!("goto L{t}"))));
                        return;
                    }
                    current = Some(*t);
                }
                Exit::Branch { cond, yes, no } => {
                    let (yes, no) = (*yes, *no);
                    if self.is_back(id, yes) || self.is_back(id, no) {
                        // Loop footer (for/repeat): jump back while it holds.
                        let (back, cont, line) = if self.is_back(id, yes) {
                            (yes, no, format!("if {cond} then goto L{yes} end"))
                        } else {
                            (no, yes, format!("if not ({cond}) then goto L{no} end"))
                        };
                        labels[back] = 1;
                        out.push((depth, EmitLine::Owned(line)));
                        current = Some(cont);
                        continue;
                    }
                    let join = ipdom[id];
                    if Some(yes) == join {
                        out.push((depth, EmitLine::Owned(format!("if not ({cond}) then"))));
                        self.emit(
                            no,
                            join,
                            depth + 1,
                            ipdom,
                            preds,
                            out,
                            emitted,
                            labels,
                            starts,
                        );
                    } else {
                        out.push((depth, EmitLine::Owned(format!("if {cond} then"))));
                        self.emit(
                            yes,
                            join,
                            depth + 1,
                            ipdom,
                            preds,
                            out,
                            emitted,
                            labels,
                            starts,
                        );
                        let mut no = no;
                        // `else if` with nothing else in between reads as `elseif`.
                        while Some(no) != join {
                            let next = &self.blocks[no];
                            match &next.exit {
                                Exit::Branch {
                                    cond,
                                    yes,
                                    no: other,
                                } if next.stmts.is_empty()
                                    && preds[no] == 1
                                    && emitted[no] == 0
                                    && ipdom[no] == join
                                    && Some(*yes) != join
                                    && !self.is_back(no, *yes)
                                    && !self.is_back(no, *other) =>
                                {
                                    emitted[no] = 1;
                                    starts[no] = Some((out.len(), depth));
                                    out.push((
                                        depth,
                                        EmitLine::Owned(format!("elseif {cond} then")),
                                    ));
                                    self.emit(
                                        *yes,
                                        join,
                                        depth + 1,
                                        ipdom,
                                        preds,
                                        out,
                                        emitted,
                                        labels,
                                        starts,
                                    );
                                    no = *other;
                                }
                                _ => {
                                    out.push((depth, EmitLine::Ref("else")));
                                    self.emit(
                                        no,
                                        join,
                                        depth + 1,
                                        ipdom,
                                        preds,
                                        out,
                                        emitted,
                                        labels,
                                        starts,
                                    );
                                    break;
                                }
                            }
                        }
                    }
                    out.push((depth, EmitLine::Ref("end")));
                    current = join;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
