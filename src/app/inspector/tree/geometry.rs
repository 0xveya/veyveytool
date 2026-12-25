//! Where the fight chart's parts go: for each state a heading, then its
//! questions from left to right and what it picks behind the last answer.
use super::super::*;
use super::LINE;
use tiles::Look;
use veyveytool_inspector::fight::{Follow, Place as Where, Plan, Range, Side, State, Step, Tree};

const LABEL_WIDTH: f32 = 102.;
/// A side and a distance in one.
const PLACE_WIDTH: f32 = 158.;
/// Between a node and the next column, where the lines run.
const GAP_X: f32 = 18.;
/// Between act tiles.
const GAP: f32 = 6.;
const ROW_GAP: f32 = 12.;
/// Between the answers to the first question.
const GROUP_GAP: f32 = 14.;
const HEADING: f32 = 34.;
/// A narrower chart than this scrolls sideways.
const MIN_WIDTH: f32 = 640.;
/// Text of a node, for how many lines it takes.
const CHAR_WIDTH: f32 = 6.6;
const PADDING: f32 = 20.;
pub(super) const LINE_HEIGHT: f32 = 18.;
/// Room under the last row, so it can be moved out from under the circle.
const BOTTOM: f32 = 260.;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Level {
    /// A state of its own ("When you are guarding").
    State,
    Side,
    Distance,
    /// What it does once, when a phase begins.
    First,
    /// Something that makes other moves take over.
    Special,
}

/// Where you have to be for a row, in the 3D view's terms.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Place {
    pub angle: Option<f32>,
    pub distance: Option<f32>,
}

pub(super) struct Node {
    pub rect: graph::Rect,
    pub text: String,
    /// The angles, which the text rounds to a side.
    pub detail: Option<String>,
    pub level: Level,
    /// Where a click puts you.
    pub place: Option<Place>,
    /// The special case a click assumes.
    pub special: Option<usize>,
}

pub(super) struct Pick {
    pub rect: graph::Rect,
    pub what: What,
    pub chance: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum What {
    Act(u32),
    /// It picks no act.
    Nothing,
    /// What follows an attack, or that attack.
    Steps(Arc<[Step]>),
}

/// Follow-ups are numbered in their plan: the steps behind the numbers.
type Chains = [Arc<[Step]>];

/// What it picks after the last answer.
pub(super) struct Row {
    pub rect: graph::Rect,
    /// The node of that answer.
    pub node: usize,
    place: Answers,
}

impl Row {
    pub fn contains(&self, angle: f32, distance: f32) -> bool {
        let Answers { side, from, to } = &self.place;
        (side.as_ref()).is_none_or(|side| side.contains(angle))
            && distance >= *from
            && to.is_none_or(|to| distance < to)
    }
}

/// Where the answers on the way to a row put you.
#[derive(Clone, Default)]
struct Answers {
    side: Option<Side>,
    from: f32,
    to: Option<f32>,
}

impl Answers {
    fn and(&self, place: &Where) -> Self {
        let mut out = self.clone();
        match place {
            Where::Side(side) => out.side = Some(side.clone()),
            Where::Distance { from, to } => (out.from, out.to) = (*from, *to),
        }
        out
    }

    /// Every place a plan tells apart, with what it picks there.
    fn places<'a>(&self, plan: &'a Plan) -> Vec<(Self, &'a Range)> {
        match plan {
            Plan::Pick(range) => vec![(self.clone(), range)],
            Plan::Ask(answers) => (answers.iter())
                .flat_map(|(place, plan)| self.and(place).places(plan))
                .collect(),
        }
    }

    /// "Front, under 5 m", or nothing when it is anywhere.
    fn label(&self) -> Option<String> {
        let side = self.side.as_ref().filter(|side| !side.is_all_around());
        let far = (self.from > 0. || self.to.is_some()).then(|| {
            let (from, to) = (self.from, self.to);
            Where::Distance { from, to }.label()
        });
        match (side.map(Side::label), far) {
            (Some(side), Some(far)) => Some(format!("{side}, {}", far.to_lowercase())),
            (side, far) => side.or(far),
        }
    }
}

#[derive(Default)]
pub(super) struct Geometry {
    pub nodes: Vec<Node>,
    pub picks: Vec<Pick>,
    pub rows: Vec<Row>,
    lines: Vec<([f32; 2], [f32; 2])>,
    pub size: [f32; 2],
}

/// What a plan's acts are and how they are drawn.
#[derive(Clone, Copy)]
struct Kind<'a> {
    look: Look,
    /// For follow-ups.
    chains: Option<&'a Chains>,
}

/// Height of a node this wide with `text` wrapped in it.
fn node_height(text: &str, width: f32) -> f32 {
    let fits = ((width - PADDING) / CHAR_WIDTH).max(1.);
    let mut lines = 1;
    let mut used = 0.;
    for word in text.split_whitespace() {
        let length = word.chars().count() as f32;
        if used > 0. && used + 1. + length > fits {
            lines += 1;
            used = 0.;
        }
        // A word longer than the line breaks in itself.
        lines += ((length / fits).ceil() as usize).saturating_sub(1);
        used += length + if used > 0. { 1. } else { 0. };
    }
    lines as f32 * LINE_HEIGHT + 16.
}

/// The middle of a range, and a little into an open one.
fn middle(from: f32, to: Option<f32>) -> f32 {
    to.map_or(from + 2., |to| (from + to) / 2.)
}

/// The middle of the first of the spans, which may wrap.
fn middle_angle(side: &Side) -> Option<f32> {
    let (from, to) = side.spans.first().filter(|_| !side.is_all_around())?;
    Some((from + (to - from).rem_euclid(360.) / 2.).rem_euclid(360.))
}

impl Geometry {
    /// A node with its middle at `y`.
    fn node(&mut self, (x, y): (f32, f32), width: f32, text: String, level: Level) -> graph::Rect {
        let height = node_height(&text, width);
        let rect = (x, y - height / 2., width, height);
        self.nodes.push(Node {
            rect,
            text,
            detail: None,
            level,
            place: None,
            special: None,
        });
        rect
    }

    fn connect(&mut self, from: graph::Rect, to: graph::Rect) {
        self.lines.push((
            [from.0 + from.2, from.1 + from.3 / 2.],
            [to.0, to.1 + to.3 / 2.],
        ));
    }

    /// The acts from `x`, `y` on, in as many rows as the width needs.
    /// Returns their height.
    fn tiles(
        &mut self,
        (x, y): (f32, f32),
        look: Look,
        picks: impl Iterator<Item = (What, Option<f64>)>,
    ) -> f32 {
        let [width, height] = look.size();
        let fits = (self.size[0] - x + GAP) / (width + GAP);
        let columns = (fits as usize).max(1);
        let mut bottom: f32 = 0.;
        for (index, (what, chance)) in picks.enumerate() {
            let left = x + (index % columns) as f32 * (width + GAP);
            let top = (index / columns) as f32 * (height + GAP);
            self.picks.push(Pick {
                rect: (left, y + top, width, height),
                what,
                chance,
            });
            bottom = bottom.max(top + height);
        }
        bottom
    }

    /// What it picks in one place. Returns the height.
    fn pick(&mut self, at: (f32, f32), kind: Kind<'_>, range: &Range) -> f32 {
        let what = |act: u32| match kind.chains {
            Some(chains) => chains.get(act as usize).cloned().map(What::Steps),
            None => Some(What::Act(act)),
        };
        // After an attack it often just goes back to picking.
        let waits = kind.chains.is_none() && (range.acts.is_empty() || range.none > 0.01);
        let acts = (range.acts.iter())
            .filter_map(|(act, chance)| Some((what(*act)?, Some(*chance))))
            .chain(waits.then_some((What::Nothing, Some(range.none))));
        self.tiles(at, kind.look, acts)
    }

    /// A question's answers under each other and what comes of them to the
    /// right. Returns the height and the nodes of the answers.
    fn ask(
        &mut self,
        (x, y): (f32, f32),
        kind: Kind<'_>,
        answers: &[(Where, Plan)],
        so_far: &Answers,
    ) -> (f32, Vec<graph::Rect>) {
        let next_x = x + LABEL_WIDTH + GAP_X;
        let mut nodes = Vec::new();
        let mut top = y;
        for (place, plan) in answers {
            let here = so_far.and(place);
            let text = place.label();
            let height = node_height(&text, LABEL_WIDTH);
            // Beside the first tiles, where the eye starts to read.
            let first = height.max(kind.look.size()[1].min(height + 28.));
            let level = match place {
                Where::Side(_) => Level::Side,
                Where::Distance { .. } => Level::Distance,
            };
            let rect = self.node((x, top + first / 2.), LABEL_WIDTH, text, level);
            let index = self.nodes.len() - 1;
            if let Some(node) = self.nodes.last_mut() {
                node.place = Some(match place {
                    Where::Side(side) => {
                        node.detail = Some(side.degrees());
                        Place {
                            angle: middle_angle(side),
                            distance: None,
                        }
                    }
                    Where::Distance { from, to } => Place {
                        angle: so_far.side.as_ref().and_then(middle_angle),
                        distance: Some(middle(*from, *to)),
                    },
                });
            }
            let used = match plan {
                Plan::Pick(range) => {
                    let used = self.pick((next_x, top), kind, range).max(first);
                    self.connect(rect, (next_x - 6., rect.1, 0., rect.3));
                    self.rows.push(Row {
                        rect: (x - 6., top - 5., self.size[0] - x + 12., used + 10.),
                        node: index,
                        place: here,
                    });
                    used
                }
                Plan::Ask(answers) => {
                    let (used, below) = self.ask((next_x, top), kind, answers, &here);
                    for answer in below {
                        self.connect(rect, answer);
                    }
                    used.max(first)
                }
            };
            nodes.push(rect);
            top += used + ROW_GAP;
        }
        (top - ROW_GAP - y, nodes)
    }

    /// The moves that take over when one thing is different, from `y` on.
    /// Returns where they end.
    fn special_cases(&mut self, mut y: f32, tree: &Tree, look: Look) -> f32 {
        y = self.heading(y, "Special cases");
        let label_width = 2. * LABEL_WIDTH + GAP_X;
        let next_x = label_width + GAP_X;
        for (index, special) in tree.specials.iter().enumerate() {
            let mut text = special.cause.label();
            let others: Vec<String> = special.or.iter().map(|cause| cause.label()).collect();
            let more = others.iter().filter(|other| **other != text).count();
            if more > 0 {
                text = format!("{text} (or {more} more)");
            }
            let acts = special
                .acts
                .iter()
                .map(|(act, chance)| (What::Act(*act), Some(*chance)));
            let height = node_height(&text, label_width);
            let used = self.tiles((next_x, y), look, acts).max(height);
            let label = self.node((0., y + used / 2.), label_width, text, Level::Special);
            if let Some(node) = self.nodes.last_mut() {
                node.special = Some(index);
                node.detail = (more > 0).then(|| others.join(", "));
            }
            self.connect(label, (next_x - 6., y, 0., used));
            y += used + ROW_GAP;
        }
        y
    }

    fn heading(&mut self, y: f32, text: &str) -> f32 {
        self.nodes.push(Node {
            rect: (0., y, self.size[0], HEADING - 8.),
            text: text.to_owned(),
            detail: None,
            level: Level::State,
            place: None,
            special: None,
        });
        y + HEADING
    }

    /// What can follow which attacks, from `y` on. Returns where it ends.
    fn follow_ups(
        &mut self,
        y: f32,
        tree: &Tree,
        follows: &[Follow],
        look: Look,
        states: usize,
    ) -> f32 {
        let mut y = self.heading(y, "Follow-ups");
        let [width, height] = look.size();
        for follow in follows {
            let chains: Vec<Arc<[Step]>> = follow.chains.iter().cloned().map(Arc::from).collect();
            // The attacks it follows under each other, then what comes.
            for (index, attack) in (0u8..).zip(&follow.after) {
                let step = Step::Attack {
                    anim: *attack,
                    goal: String::new(),
                };
                self.picks.push(Pick {
                    rect: (0., y + f32::from(index) * (height + GAP), width, height),
                    what: What::Steps([step].into()),
                    chance: None,
                });
            }
            let attacks = follow.after.len() as f32 * (height + GAP) - GAP;
            let from = (width - GAP_X / 2., y, GAP_X / 2., height);
            let mut x = width + GAP_X;
            let mut from = from;
            // Only in some of the states: say in which.
            if follow.states.len() < states {
                let names = follow
                    .states
                    .iter()
                    .filter_map(|state| tree.states.get(*state));
                let names: Vec<String> = names.map(State::label).collect();
                let at = (x, y + height / 2.);
                let node = self.node(at, LABEL_WIDTH, names.join(", "), Level::First);
                self.connect(from, node);
                from = node;
                x += LABEL_WIDTH + GAP_X;
            }
            let kind = Kind {
                look,
                chains: Some(&chains),
            };
            let mut top = y;
            for (place, range) in Answers::default().places(&follow.plan) {
                let mut at = x;
                let mut first = height;
                match place.label() {
                    None => self.connect(from, (x - 6., from.1, 0., from.3)),
                    Some(text) => {
                        first = node_height(&text, PLACE_WIDTH).max(height);
                        let middle = (x, top + first / 2.);
                        let node = self.node(middle, PLACE_WIDTH, text, Level::Distance);
                        self.connect(from, node);
                        if let Some(node) = self.nodes.last_mut() {
                            node.detail = place.side.as_ref().map(Side::degrees);
                            node.place = Some(Place {
                                angle: place.side.as_ref().and_then(middle_angle),
                                distance: Some(self::middle(place.from, place.to)),
                            });
                        }
                        at = x + PLACE_WIDTH + GAP_X;
                        self.connect(node, (at - 6., node.1, 0., node.3));
                    }
                }
                let used = self.pick((at, top), kind, range);
                top += used.max(first) + GAP;
            }
            let used = top - GAP - y;
            y += used.max(attacks) + 2. * GROUP_GAP;
        }
        y
    }

    /// The chart with `hp` left, 0–1, as wide as it may be.
    pub fn new(tree: &Tree, hp: f32, width: f32, look: Look) -> Self {
        let width = width.max(MIN_WIDTH) - 12.;
        let mut out = Self {
            size: [width, 0.],
            ..Self::default()
        };
        let shown: Vec<_> = (tree.states.iter())
            .filter_map(|state| Some((state, state.phases.iter().find(|p| p.contains(hp))?)))
            .collect();
        let kind = Kind { look, chains: None };
        let mut y = 0.;
        for (state, phase) in &shown {
            if tree.states.len() > 1 {
                out.nodes.push(Node {
                    rect: (0., y, width, HEADING - 8.),
                    text: state.label(),
                    detail: None,
                    level: Level::State,
                    place: None,
                    special: None,
                });
                y += HEADING;
            }
            for first in &phase.first {
                // The question can be long: it gets the room of two.
                let label = first.label();
                let label_width = if first.until.is_some() {
                    2. * LABEL_WIDTH + GAP_X
                } else {
                    LABEL_WIDTH
                };
                let next_x = label_width + GAP_X;
                let needed = node_height(&label, label_width);
                let height = match first.act {
                    Some(act) => out
                        .tiles(
                            (next_x, y),
                            look,
                            std::iter::once((What::Act(act), Some(1.))),
                        )
                        .max(needed),
                    None => needed.max(node_height(&first.describe(), width - next_x)),
                };
                let at = y + height / 2.;
                let label = out.node((0., at), label_width, label, Level::First);
                let does = if first.act.is_none() {
                    let text = first.describe();
                    out.node((next_x, at), width - next_x, text, Level::Distance)
                } else {
                    (next_x, y, 0., height)
                };
                out.connect(label, does);
                y += height + GROUP_GAP;
            }
            let used = match phase.plan() {
                Plan::Pick(range) => {
                    let used = out.pick((0., y), kind, &range);
                    out.rows.push(Row {
                        rect: (-6., y - 5., width + 12., used + 10.),
                        node: usize::MAX,
                        place: Answers::default(),
                    });
                    used
                }
                Plan::Ask(answers) => out.ask((0., y), kind, &answers, &Answers::default()).0,
            };
            y += used.max(0.) + 2. * GROUP_GAP;
        }
        if !tree.specials.is_empty() {
            y = out.special_cases(y, tree, look);
        }
        let follows = tree.follows(hp);
        if !follows.is_empty() {
            y = out.follow_ups(y + GROUP_GAP, tree, &follows, look, shown.len());
        }
        out.size = [width + 12., y + BOTTOM];
        out
    }
}

pub(super) fn connectors(geometry: Arc<Geometry>, scale: f32) -> AnyElement {
    canvas(
        move |bounds, _, _| bounds,
        move |bounds, _, window, _| {
            let at = |p: [f32; 2]| {
                point(
                    bounds.origin.x + px(p[0] * scale),
                    bounds.origin.y + px(p[1] * scale),
                )
            };
            let mut line = PathBuilder::stroke(px((1.5 * scale).max(0.5)));
            for (from, to) in &geometry.lines {
                line.move_to(at(*from));
                let middle = (from[0] + to[0]) / 2.;
                line.line_to(at([middle, from[1]]));
                line.line_to(at([middle, to[1]]));
                line.line_to(at(*to));
            }
            if let Ok(path) = line.build() {
                window.paint_path(path, rgb(LINE));
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Geometry, Level, Look, Tree, What, node_height};
    use veyveytool_inspector::fight::{First, Phase, Range, Side, State};

    fn phase(hp_from: f32, hp_to: f32, sides: Vec<Side>) -> Phase {
        Phase {
            hp_from,
            hp_to,
            first: vec![],
            sides,
        }
    }

    fn tree(phases: Vec<Phase>) -> Tree {
        Tree {
            states: vec![State {
                when: vec![],
                phases,
            }],
            ..Default::default()
        }
    }

    fn range(from: f32, to: Option<f32>, acts: &[u32]) -> Range {
        Range {
            from,
            to,
            acts: acts.iter().map(|act| (*act, 0.25)).collect(),
            none: 0.,
        }
    }

    fn side(from: f32, to: f32, ranges: Vec<Range>) -> Side {
        Side {
            spans: vec![(from, to)],
            ranges,
        }
    }

    fn acts(geometry: &Geometry) -> Vec<Option<u32>> {
        (geometry.picks.iter())
            .map(|pick| match pick.what {
                What::Act(act) => Some(act),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn act_tiles_wrap_and_nothing_overlaps() {
        let ranges = vec![range(0., Some(5.), &[1, 2, 3, 4, 5]), range(5., None, &[6])];
        let mut all = phase(
            0.,
            1.,
            vec![side(0., 180., ranges), side(180., 360., vec![])],
        );
        all.first = vec![First {
            act: Some(9),
            steps: vec![],
            until: None,
        }];
        let geometry = Geometry::new(&tree(vec![all]), 1., 640., Look::Picture);
        assert_eq!(acts(&geometry), [9, 1, 2, 3, 4, 5, 6].map(Some));
        let nodes = geometry.nodes.iter().map(|node| node.rect);
        let rects: Vec<_> = nodes.chain(geometry.picks.iter().map(|p| p.rect)).collect();
        for (i, (ax, ay, aw, ah)) in rects.iter().enumerate() {
            assert!(ax + aw <= geometry.size[0] && ay + ah <= geometry.size[1]);
            for (bx, by, bw, bh) in &rects[i + 1..] {
                assert!(ax + aw <= *bx || bx + bw <= *ax || ay + ah <= *by || by + bh <= *ay);
            }
        }
        // The second row starts under the first one.
        let near = &geometry.picks[1..6];
        let second = near.iter().find(|pick| pick.rect.1 > near[0].rect.1);
        assert_eq!(second.map(|pick| pick.rect.0), Some(near[0].rect.0));
    }

    #[test]
    fn only_the_phase_it_is_in_is_shown() {
        let all_around = |act| vec![side(0., 360., vec![range(0., None, &[act])])];
        let tree = tree(vec![
            phase(0.5, 1., all_around(1)),
            phase(0., 0.5, all_around(2)),
        ]);
        assert_eq!(
            acts(&Geometry::new(&tree, 1., 700., Look::Small)),
            [Some(1)]
        );
        assert_eq!(
            acts(&Geometry::new(&tree, 0.3, 700., Look::Small)),
            [Some(2)]
        );
    }

    #[test]
    fn only_questions_that_matter_are_asked() {
        let levels = |sides| {
            let tree = tree(vec![phase(0., 1., sides)]);
            let geometry = Geometry::new(&tree, 1., 700., Look::Small);
            geometry.nodes.iter().map(|n| n.level).collect::<Vec<_>>()
        };
        let near = |act| vec![range(0., None, &[act])];
        assert_eq!(levels(vec![side(0., 360., near(1))]), []);
        let sides = vec![side(315., 45., near(1)), side(45., 315., near(2))];
        assert_eq!(levels(sides), [Level::Side, Level::Side]);
    }

    #[test]
    fn a_range_without_acts_waits() {
        let empty = Range {
            none: 1.,
            ..range(0., None, &[])
        };
        let tree = tree(vec![phase(0., 1., vec![side(0., 360., vec![empty])])]);
        let geometry = Geometry::new(&tree, 1., 700., Look::Small);
        assert_eq!(acts(&geometry), [None]);
        assert_eq!(geometry.picks[0].chance, Some(1.));
    }

    #[test]
    fn a_row_knows_where_you_have_to_stand() {
        let ranges = || vec![range(0., Some(5.), &[1]), range(5., None, &[2])];
        let behind = vec![range(0., Some(5.), &[3]), range(5., None, &[4])];
        let sides = vec![side(315., 45., ranges()), side(45., 315., behind)];
        let geometry = Geometry::new(&tree(vec![phase(0., 1., sides)]), 1., 700., Look::Small);
        let at = |angle, distance| {
            let rows = geometry.rows.iter().enumerate();
            rows.filter(|(_, row)| row.contains(angle, distance))
                .map(|(index, _)| index)
                .collect::<Vec<_>>()
        };
        assert_eq!(at(0., 2.), [0]);
        assert_eq!(at(350., 9.), [1]);
        assert_eq!(at(180., 5.), [3]);
    }

    #[test]
    fn long_text_gets_more_lines() {
        assert_eq!(node_height("Front", 112.), node_height("Behind-left", 112.));
        assert!(node_height("Front-right or Behind-left", 112.) > node_height("Front", 112.));
        assert!(node_height(&"x".repeat(60), 112.) > node_height("x", 112.) * 2.);
    }

    #[test]
    fn wider_charts_have_more_tiles_in_a_row() {
        let acts: Vec<u32> = (1..=20).collect();
        let sides = vec![side(0., 360., vec![range(0., None, &acts)])];
        let tree = tree(vec![phase(0., 1., sides)]);
        let in_a_row = |width| {
            let geometry = Geometry::new(&tree, 1., width, Look::Small);
            (geometry.picks.iter())
                .filter(|pick| pick.rect.1 == 0.)
                .count()
        };
        assert!(in_a_row(1200.) > in_a_row(700.));
        assert_eq!(in_a_row(0.), in_a_row(640.));
    }
}
