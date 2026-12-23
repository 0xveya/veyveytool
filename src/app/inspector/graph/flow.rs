//! A function's control flow as laid-out nodes and edges.
use super::super::*;
use super::Rect;
use std::collections::BTreeSet;
use veyveytool_inspector::fight::human;
use veyveytool_inspector::luadec::Block;
use veyveytool_labels::{Book, Scope};

/// Node width, the gaps between nodes and the lines shown before "… more".
const NODE_W: f32 = 320.;
const GAP_X: f32 = 56.;
pub(in crate::app::inspector) const GAP_Y: f32 = 46.;
const MAX_LINES: usize = 12;
pub(in crate::app::inspector) const LINE_H: f32 = 17.;

pub(in crate::app::inspector) fn act_number(text: &str) -> Option<u32> {
    text.strip_prefix("Act ")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

fn simplify_esd(function: &mut FunctionView) {
    for block in &mut function.graph.blocks {
        if let Exit::Branch { cond, yes, .. } = &block.exit
            && matches!(cond.trim(), "true" | "1")
        {
            block.exit = Exit::Goto(*yes);
        }
    }
    let redirect = |mut target: usize| {
        let mut seen = Vec::new();
        while !seen.contains(&target) {
            seen.push(target);
            let block = &function.graph.blocks[target];
            if !block.stmts.is_empty() {
                break;
            }
            if let Exit::Goto(next) = block.exit {
                target = next;
            } else {
                break;
            }
        }
        target
    };
    let targets: Vec<_> = (0..function.graph.blocks.len()).map(redirect).collect();
    for block in &mut function.graph.blocks {
        match &mut block.exit {
            Exit::Goto(target) => *target = targets[*target],
            Exit::Branch { yes, no, .. } => {
                *yes = targets[*yes];
                *no = targets[*no];
            }
            Exit::Return => {}
        }
    }
}

/// Keep each weighted act visible as its own preview card.
fn split_acts(function: &mut FunctionView) {
    let source = &function.graph.blocks;
    let mut entries = Vec::new();
    let mut blocks = Vec::new();
    let stride = source.iter().map(|b| b.stmts.len() + 1).max().unwrap_or(1);
    for block in source {
        entries.push(blocks.len());
        let split = block.stmts.iter().any(|s| act_number(&s.text).is_some());
        let count = if split {
            block.stmts.len() + usize::from(matches!(block.exit, Exit::Branch { .. }))
        } else {
            1
        };
        for part in 0..count {
            blocks.push(Block {
                id: blocks.len(),
                start: block.start.saturating_mul(stride) + part,
                end: block.end.saturating_mul(stride) + part,
                stmts: if split {
                    block.stmts.get(part).cloned().into_iter().collect()
                } else {
                    block.stmts.clone()
                },
                exit: if part + 1 < count {
                    Exit::Goto(blocks.len() + 1)
                } else {
                    block.exit.clone()
                },
            });
        }
    }
    for (index, block) in source.iter().enumerate() {
        let last = entries.get(index + 1).copied().unwrap_or(blocks.len()) - 1;
        blocks[last].exit = match &block.exit {
            Exit::Goto(t) => Exit::Goto(entries[*t]),
            Exit::Branch { cond, yes, no } => Exit::Branch {
                cond: cond.clone(),
                yes: entries[*yes],
                no: entries[*no],
            },
            Exit::Return => Exit::Return,
        };
    }
    function.graph.blocks = blocks;
}

/// ESD states precede their condition blocks in storage; visit in flow order.
fn esd_layout(graph: &veyveytool_inspector::Graph) -> Vec<(usize, usize)> {
    let mut order: Vec<_> = (0..graph.blocks.len()).collect();
    order.sort_by_key(|i| graph.blocks[*i].start);
    let mut rows = vec![0; order.len()];
    for id in &order {
        for (next, _) in graph.successors(*id) {
            if !graph.is_back(*id, next) {
                rows[next] = rows[next].max(rows[*id] + 1);
            }
        }
    }
    let mut columns = HashMap::<usize, usize>::new();
    rows.into_iter()
        .map(|row| {
            let column = columns.entry(row).or_default();
            let result = (*column, row);
            *column += 1;
            result
        })
        .collect()
}

/// From, to, the branch label ("yes", "no" or empty) and whether it loops back.
pub(in crate::app::inspector) type Edge = (usize, usize, &'static str, bool);
/// A node's line and the attack it plays.
type NodeLine = (String, Option<u32>);

/// How a function's blocks read as nodes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    /// Decompiled Lua, one node per block.
    Code,
    /// Plain English, one node per weighted act.
    Plain,
    /// Dark Souls II's ezstate machines.
    States,
}

impl Style {
    fn of(function: &FunctionView, raw: bool) -> Self {
        if function.name.starts_with("StateGroup_") {
            Self::States
        } else if raw {
            Self::Code
        } else {
            Self::Plain
        }
    }

    fn title(self, id: usize, block: &Block) -> String {
        match (self, &block.exit) {
            (Self::States, Exit::Branch { cond, .. }) => human::esd_condition(cond),
            (Self::States, _) => block
                .stmts
                .iter()
                .find(|s| !s.text.starts_with("--"))
                .map(|s| human::esd_statement(&s.text))
                .or_else(|| state_number(block).map(|id| format!("State {id}")))
                .unwrap_or_else(|| "End".into()),
            (Self::Code, Exit::Branch { .. }) => format!("decision {id}"),
            (Self::Code, Exit::Return) => format!("end {id}"),
            (Self::Code, Exit::Goto(_)) => format!("step {id}"),
            (Self::Plain, Exit::Branch { cond, .. }) => {
                format!("{}?", cond.trim().trim_end_matches('?').trim_end())
            }
            (Self::Plain, _) => block
                .stmts
                .first()
                .map(|s| s.text.clone())
                .unwrap_or_else(|| "End".into()),
        }
    }

    /// The lines under a node's title, cut to a few unless it is expanded.
    fn lines(self, block: &Block, expanded: bool) -> Vec<NodeLine> {
        // Outside the code view the first statement already is the title.
        let titled = self != Self::Code && !matches!(block.exit, Exit::Branch { .. });
        let mut lines: Vec<_> = block
            .stmts
            .iter()
            .filter(|s| self != Self::States || !s.text.starts_with("--"))
            .skip(usize::from(titled))
            .flat_map(|s| {
                s.text.lines().map(|text| {
                    (
                        if self == Self::States {
                            human::esd_statement(text)
                        } else {
                            text.to_owned()
                        },
                        s.attacks.first().map(|a| a.animation),
                    )
                })
            })
            .collect();
        let limit = if self == Self::Code { 3 } else { MAX_LINES };
        if expanded {
            lines.push(("Show less".into(), None));
        } else if lines.len() > limit {
            let extra = lines.len() - limit;
            lines.truncate(limit);
            lines.push((format!("… {extra} more"), None));
        }
        lines
    }

    fn height(self, block: &Block, title: &str, lines: usize) -> f32 {
        let extra = match block.exit {
            Exit::Branch { .. } if self == Self::Code => 1.6,
            Exit::Return => 1.,
            Exit::Branch { .. } | Exit::Goto(_) => 0.,
        };
        let header = if self == Self::Code { 26. } else { 42. };
        let height = header + (lines as f32 + extra).max(1.) * LINE_H;
        let preview = match self {
            Self::Code => false,
            Self::Plain => act_number(title).is_some(),
            Self::States => {
                act_number(title).is_some() || block.stmts.iter().any(|s| !s.attacks.is_empty())
            }
        };
        if preview { height.max(88.) } else { height }
    }
}

/// The ezstate state a block starts, from the decompiler's comment.
fn state_number(block: &Block) -> Option<&str> {
    block.stmts.first()?.text.strip_prefix("-- state ")
}

/// A block's statements before renaming, for the tooltip and rename menu.
fn original_text(block: &Block) -> String {
    let mut text = block
        .stmts
        .iter()
        .map(|s| s.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    if let Exit::Branch { cond, .. } = &block.exit {
        text.push('\n');
        text.push_str(cond);
    }
    if let Some(state) = state_number(block) {
        text.push_str(&format!("\nState {state}"));
    }
    text
}

fn apply_names(function: &mut FunctionView, style: Style, labels: &Book, scope: &Scope) {
    let render = |text: &str| {
        if style == Style::Plain {
            labels.render(scope, text).text
        } else {
            labels.render_lua(scope, text).text
        }
    };
    for block in &mut function.graph.blocks {
        for stmt in &mut block.stmts {
            stmt.text = render(&stmt.text);
        }
        if let Exit::Branch { cond, .. } = &mut block.exit {
            *cond = render(cond);
        }
    }
}

/// Place nodes on the `(column, row)` grid, each row as tall as its tallest
/// node; unreachable nodes take no space.
fn arrange(
    places: &[(usize, usize)],
    reachable: &[bool],
    heights: &[f32],
) -> (Vec<Rect>, [f32; 2]) {
    let rows = places.iter().map(|(_, r)| *r).max().unwrap_or(0) + 1;
    let cols = places.iter().map(|(c, _)| *c).max().unwrap_or(0) + 1;
    let mut row_h = vec![0f32; rows];
    for (id, (_, r)) in places.iter().enumerate() {
        if reachable[id] {
            row_h[*r] = row_h[*r].max(heights[id]);
        }
    }
    let mut row_y = vec![24f32; rows];
    for r in 1..rows {
        row_y[r] = row_y[r - 1] + row_h[r - 1] + GAP_Y;
    }
    let rects = places
        .iter()
        .enumerate()
        .map(|(id, (c, r))| {
            (
                24. + *c as f32 * (NODE_W + GAP_X),
                row_y[*r],
                NODE_W,
                heights[id],
            )
        })
        .collect();
    let width = 24. + cols as f32 * (NODE_W + GAP_X) + 60.;
    let height = row_y[rows - 1] + row_h[rows - 1] + 40.;
    (rects, [width, height])
}

pub(in crate::app::inspector) struct FlowGeometry {
    pub function: FunctionView,
    source: FunctionView,
    labels: Book,
    scope: Scope,
    pub originals: Vec<String>,
    pub reachable: Vec<bool>,
    pub rects: Vec<Rect>,
    pub edges: Vec<Edge>,
    pub size: [f32; 2],
    pub titles: Vec<String>,
    lines: Vec<Vec<NodeLine>>,
    expanded: BTreeSet<usize>,
    style: Style,
    pub code: Vec<Vec<lua::Line>>,
    pub conditions: Vec<lua::Line>,
}

impl FlowGeometry {
    pub fn lines(&self, id: usize) -> &[NodeLine] {
        &self.lines[id]
    }

    /// Nodes read as plain English instead of code.
    pub fn plain(&self) -> bool {
        self.style != Style::Code
    }

    pub fn is_state_group(&self) -> bool {
        self.style == Style::States
    }

    pub fn toggle(&self, id: usize) -> Self {
        let mut expanded = self.expanded.clone();
        if !expanded.remove(&id) {
            expanded.insert(id);
        }
        Self::build(
            self.source.clone(),
            self.style,
            expanded,
            &self.labels,
            &self.scope,
        )
    }

    pub fn new(function: FunctionView, raw: bool, labels: &Book, scope: &Scope) -> Self {
        let style = Style::of(&function, raw);
        Self::build(function, style, Default::default(), labels, scope)
    }

    fn build(
        mut function: FunctionView,
        style: Style,
        expanded: BTreeSet<usize>,
        labels: &Book,
        scope: &Scope,
    ) -> Self {
        let source = function.clone();
        match style {
            Style::Code => {}
            Style::Plain => split_acts(&mut function),
            Style::States => simplify_esd(&mut function),
        }
        let originals = function.graph.blocks.iter().map(original_text).collect();
        apply_names(&mut function, style, labels, scope);
        let graph = &function.graph;
        let blocks = &graph.blocks;
        let titles: Vec<String> = blocks
            .iter()
            .enumerate()
            .map(|(id, block)| style.title(id, block))
            .collect();
        let lines: Vec<Vec<NodeLine>> = blocks
            .iter()
            .enumerate()
            .map(|(id, block)| style.lines(block, expanded.contains(&id)))
            .collect();
        let (code, conditions) = highlight_nodes(blocks, &lines);
        let heights: Vec<f32> = blocks
            .iter()
            .enumerate()
            .map(|(id, block)| style.height(block, &titles[id], lines[id].len()))
            .collect();
        let reachable = graph.reachable();
        let mut places = if style == Style::States {
            esd_layout(graph)
        } else {
            graph.layout()
        };
        for (id, place) in places.iter_mut().enumerate() {
            if !reachable[id] {
                *place = (0, 0);
            }
        }
        let (rects, size) = arrange(&places, &reachable, &heights);
        let edges = graph
            .edges()
            .into_iter()
            .filter(|e| reachable[e.from])
            .map(|e| (e.from, e.to, e.label, e.back))
            .collect();
        Self {
            function,
            source,
            labels: labels.clone(),
            scope: scope.clone(),
            originals,
            code,
            conditions,
            titles,
            lines,
            expanded,
            style,
            reachable,
            rects,
            edges,
            size,
        }
    }
}

/// Highlighted lines per node, and each decision's condition.
fn highlight_nodes(
    blocks: &[Block],
    lines: &[Vec<NodeLine>],
) -> (Vec<Vec<lua::Line>>, Vec<lua::Line>) {
    let texts: Vec<String> = lines
        .iter()
        .flat_map(|lines| lines.iter().map(|(text, _)| text.clone()))
        .chain(blocks.iter().map(|block| match &block.exit {
            Exit::Branch { cond, .. } => format!("if {}", cond.trim().trim_end_matches('?')),
            _ => String::new(),
        }))
        .collect();
    let mut highlighted = lua::highlight(&texts).into_iter();
    let code = lines
        .iter()
        .map(|lines| highlighted.by_ref().take(lines.len()).collect())
        .collect();
    (code, highlighted.collect())
}

#[cfg(test)]
mod tests {
    use super::{
        Block, Exit, FlowGeometry, FunctionView, GAP_Y, MAX_LINES, Style, arrange, simplify_esd,
        split_acts,
    };
    use veyveytool_inspector::luadec::{Graph, Stmt};

    fn block(id: usize, texts: &[&str], exit: Exit) -> Block {
        Block {
            id,
            start: id,
            end: id,
            stmts: texts
                .iter()
                .map(|text| Stmt {
                    text: (*text).into(),
                    attacks: vec![],
                })
                .collect(),
            exit,
        }
    }

    fn function(name: &str, blocks: Vec<Block>) -> FunctionView {
        FunctionView {
            name: name.into(),
            params: vec![],
            line: 0,
            depth: 1,
            attacks: vec![],
            graph: Graph { blocks },
        }
    }

    #[test]
    fn unconditional_esd_checks_become_direct_edges() {
        let mut function = function(
            "StateGroup_1",
            vec![
                block(0, &["-- state 0"], Exit::Goto(2)),
                block(1, &["-- state 1"], Exit::Return),
                block(
                    2,
                    &[],
                    Exit::Branch {
                        cond: "true".into(),
                        yes: 1,
                        no: 0,
                    },
                ),
            ],
        );
        simplify_esd(&mut function);
        assert!(matches!(function.graph.blocks[0].exit, Exit::Goto(1)));
        assert_eq!(function.graph.reachable(), vec![true, true, false]);
    }

    #[test]
    fn esd_checks_that_loop_forever_still_terminate() {
        let mut function = function(
            "StateGroup_1",
            vec![block(0, &[], Exit::Goto(1)), block(1, &[], Exit::Goto(0))],
        );
        simplify_esd(&mut function);
        assert_eq!(function.graph.blocks.len(), 2);
    }

    #[test]
    fn weighted_acts_become_chained_nodes_and_keep_the_exits() {
        let mut function = function(
            "Activate",
            vec![
                block(
                    0,
                    &["Act 01 · relative weight 5", "Act 02 · relative weight 9"],
                    Exit::Goto(1),
                ),
                block(1, &["a", "b"], Exit::Goto(0)),
            ],
        );
        split_acts(&mut function);
        let blocks = &function.graph.blocks;
        assert_eq!(
            blocks.iter().map(|b| b.stmts.len()).collect::<Vec<_>>(),
            [1, 1, 2]
        );
        assert!(matches!(blocks[0].exit, Exit::Goto(1)));
        assert!(matches!(blocks[1].exit, Exit::Goto(2)));
        assert!(matches!(blocks[2].exit, Exit::Goto(0)));
        assert!(blocks.windows(2).all(|b| b[0].start < b[1].start));
    }

    #[test]
    fn rows_grow_with_reachable_nodes_only() {
        let places = [(0, 0), (1, 0), (0, 1)];
        let (rects, size) = arrange(&places, &[true, false, true], &[50., 900., 30.]);
        assert_eq!(rects[2].1, rects[0].1 + 50. + GAP_Y);
        assert_eq!(size[1], rects[2].1 + 30. + 40.);
        assert!(rects[1].0 >= rects[0].0 + rects[0].2);
        let (rects, _) = arrange(&[], &[], &[]);
        assert!(rects.is_empty());
    }

    #[test]
    fn long_nodes_are_cut_until_expanded() {
        let texts: Vec<String> = (0..MAX_LINES + 4).map(|i| format!("line {i}")).collect();
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        let node = block(0, &texts, Exit::Return);
        // The first statement is the node's title.
        let cut = Style::Plain.lines(&node, false);
        assert_eq!(cut.len(), MAX_LINES + 1);
        assert_eq!(cut[0].0, "line 1");
        assert_eq!(cut[MAX_LINES].0, "… 3 more");
        let all = Style::Plain.lines(&node, true);
        assert_eq!(all.len(), MAX_LINES + 4);
        assert_eq!(all.last().expect("last line").0, "Show less");
        assert_eq!(Style::Code.lines(&node, false)[3].0, "… 13 more");
    }

    #[test]
    fn toggling_a_node_expands_it_and_back() {
        let scope = veyveytool_labels::Scope {
            game: "dsr".into(),
            script: "1:a".into(),
            function: None,
            functions: Default::default(),
            locals: Default::default(),
        };
        let texts = ["a()", "b()", "c()", "d()", "e()"];
        let function = function("Act01", vec![block(0, &texts, Exit::Return)]);
        let geometry = FlowGeometry::new(function, true, &Default::default(), &scope);
        assert_eq!(geometry.lines(0).len(), 4);
        assert_eq!(geometry.code[0].len(), 4);
        let open = geometry.toggle(0);
        assert_eq!(open.lines(0).len(), 6);
        assert!(open.size[1] > geometry.size[1]);
        assert_eq!(open.toggle(0).size, geometry.size);
    }
}
