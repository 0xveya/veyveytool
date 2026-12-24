//! Where the fight tree's conditions, act cards and connectors go.
use super::super::fight::percent;
use super::super::*;
use super::LINE;
use veyveytool_inspector::fight::Tree;

#[derive(Clone, Copy)]
pub(super) enum Level {
    Neutral,
    Phase,
    Position,
    Distance,
}

pub(super) struct Condition {
    pub rect: graph::Rect,
    pub text: String,
    pub level: Level,
}

pub(super) struct Pick {
    pub rect: graph::Rect,
    pub act: u32,
    pub chance: f64,
}

pub(super) struct Geometry {
    pub labels: Vec<Condition>,
    pub picks: Vec<Pick>,
    lines: Vec<([f32; 2], [f32; 2])>,
    pub size: [f32; 2],
}

impl Geometry {
    fn label(&mut self, x: f32, y: f32, text: String, level: Level) -> graph::Rect {
        let rect = (x, y + 34., 170., 44.);
        self.labels.push(Condition { rect, text, level });
        rect
    }

    fn connect(&mut self, parent: graph::Rect, child: graph::Rect) {
        self.lines.push((
            [parent.0 + parent.2, parent.1 + parent.3 / 2.],
            [child.0, child.1 + child.3 / 2.],
        ));
    }

    fn pick(&mut self, rect: graph::Rect, act: u32, chance: f64) {
        self.picks.push(Pick { rect, act, chance });
    }

    /// Put a range's `index`th act on the three-column grid at `origin` and
    /// connect it: the first column directly, the others from above.
    fn place_act(
        &mut self,
        distance: graph::Rect,
        origin: [f32; 2],
        index: usize,
        (act, chance): (u32, f64),
    ) {
        let column = index % 3;
        let row = index / 3;
        let card = (
            origin[0] + column as f32 * 124.,
            origin[1] + row as f32 * 136.,
            tiles::SIZE,
            tiles::SIZE,
        );
        self.pick(card, act, chance);
        if column == 0 {
            self.connect(distance, card);
            return;
        }
        let bus_y = card.1 - 10.;
        let bus_x = origin[0] - 16.;
        let parent_y = distance.1 + distance.3 / 2.;
        let card_x = card.0 + card.2 / 2.;
        for line in [
            ([distance.0 + distance.2, parent_y], [bus_x, parent_y]),
            ([bus_x, parent_y], [bus_x, bus_y]),
            ([bus_x, bus_y], [card_x, bus_y]),
            ([card_x, bus_y], [card_x, card.1]),
        ] {
            self.lines.push(line);
        }
    }

    pub fn new(tree: &Tree) -> Self {
        let mut out = Self {
            labels: Vec::new(),
            picks: Vec::new(),
            lines: Vec::new(),
            size: [0.; 2],
        };
        let mut y = 0.;
        let shift = if tree.states.len() > 1 { 210. } else { 0. };
        for state in &tree.states {
            let root =
                (tree.states.len() > 1).then(|| out.label(0., y, state.label(), Level::Neutral));
            for phase in &state.phases {
                let hp = out.label(shift, y, phase.label(), Level::Phase);
                if let Some(root) = root {
                    out.connect(root, hp);
                }
                for first in &phase.first {
                    let label = out.label(shift + 210., y, first.label(), Level::Position);
                    out.connect(hp, label);
                    if let Some(act) = first.act {
                        let card = (shift + 420., y, tiles::SIZE, tiles::SIZE);
                        out.pick(card, act, 1.);
                        out.connect(label, card);
                        y += 148.;
                        continue;
                    }
                    let does = out.label(shift + 420., y, first.describe(), Level::Distance);
                    out.connect(label, does);
                    y += 100.;
                }
                for side in &phase.sides {
                    let text = if side.degrees() == "all around" {
                        side.label()
                    } else {
                        format!("{} ({})", side.label(), side.degrees())
                    };
                    let angle = out.label(shift + 210., y, text, Level::Position);
                    out.connect(hp, angle);
                    for range in &side.ranges {
                        let distance = out.label(shift + 420., y, range.label(), Level::Distance);
                        out.connect(angle, distance);
                        let start = shift + 630.;
                        for (index, (act, chance)) in range.acts.iter().enumerate() {
                            out.place_act(distance, [start, y], index, (*act, *chance));
                        }
                        y += range.acts.len().div_ceil(3) as f32 * 136.;
                        if range.acts.is_empty() || range.none > 0.01 {
                            let wait = out.label(
                                shift + 630.,
                                y,
                                format!("Wait / reposition · {}", percent(range.none)),
                                Level::Distance,
                            );
                            out.connect(distance, wait);
                            y += 88.;
                        }
                        y += 12.;
                    }
                    y += 12.;
                }
                y += 12.;
            }
        }
        out.size = [shift + 1002., y + 12.];
        out
    }
}

pub(super) fn tree_connectors(geometry: Arc<Geometry>, scale: f32) -> AnyElement {
    canvas(
        move |bounds, _, _| bounds,
        move |bounds, _, window, _| {
            for (from, to) in &geometry.lines {
                let at = |p: [f32; 2]| {
                    point(
                        bounds.origin.x + px(p[0] * scale),
                        bounds.origin.y + px(p[1] * scale),
                    )
                };
                let mut line = PathBuilder::stroke(px(scale));
                line.move_to(at(*from));
                let middle = (from[0] + to[0]) / 2.;
                line.line_to(at([middle, from[1]]));
                line.line_to(at([middle, to[1]]));
                line.line_to(at(*to));
                if let Ok(path) = line.build() {
                    window.paint_path(path, rgb(LINE));
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Geometry, Tree};
    use veyveytool_inspector::fight::{First, Phase, Range, Side, State};

    fn tree(ranges: Vec<Range>) -> Tree {
        Tree {
            states: vec![State {
                when: vec![],
                phases: vec![Phase {
                    hp_from: 0.,
                    hp_to: 1.,
                    first: vec![First {
                        act: Some(9),
                        steps: vec![],
                        until: None,
                    }],
                    sides: vec![Side {
                        spans: vec![(0., 360.)],
                        ranges,
                    }],
                }],
            }],
            combos: vec![],
            assumptions: Default::default(),
            acts: Default::default(),
            after: vec![],
            incomplete: false,
        }
    }

    #[test]
    fn act_cards_wrap_and_never_overlap() {
        let range = |acts| Range {
            from: 0.,
            to: None,
            acts,
            none: 0.,
        };
        let geometry = Geometry::new(&tree(vec![
            range((1..=4).map(|act| (act, 0.25)).collect()),
            range(vec![(5, 1.)]),
        ]));
        let acts: Vec<u32> = geometry.picks.iter().map(|pick| pick.act).collect();
        assert_eq!(acts, [9, 1, 2, 3, 4, 5]);
        for (i, a) in geometry.picks.iter().enumerate() {
            let (ax, ay, aw, ah) = a.rect;
            assert!(ax + aw <= geometry.size[0] && ay + ah <= geometry.size[1]);
            for b in &geometry.picks[i + 1..] {
                let (bx, by, bw, bh) = b.rect;
                assert!(ax + aw <= bx || bx + bw <= ax || ay + ah <= by || by + bh <= ay);
            }
        }
        assert_eq!(geometry.picks[1].rect.0, geometry.picks[4].rect.0);
    }

    #[test]
    fn a_range_without_acts_waits() {
        let geometry = Geometry::new(&tree(vec![Range {
            from: 0.,
            to: None,
            acts: vec![],
            none: 1.,
        }]));
        assert_eq!(geometry.picks.len(), 1);
        let last = geometry.labels.last().expect("wait node");
        assert_eq!(last.text, "Wait / reposition · 100%");
    }
}
