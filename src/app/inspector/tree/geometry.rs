//! Where the fight chart's parts go. A question is a six-sided check, its
//! answers hang on a line beside or below it, and behind the last answer is
//! what the boss picks there. One part of the fight is shown at a time.
use super::super::*;

use tiles::{CHIP, HEIGHT, Look, WIDTH};
use veyveytool_inspector::fight::{
    Cause, First, Follow, Idle, Phase, Place as Where, Plan, Range, Side, State, Step, Tree,
};

/// The states something follows in.
const STATES_WIDTH: f32 = 156.;
/// A side and a distance in one.
const PLACE_WIDTH: f32 = 158.;
/// What makes other moves take over.
const CAUSE_WIDTH: f32 = 250.;
/// A chip's name, at most.
const NAME_WIDTH: f32 = 190.;
const ODDS_WIDTH: f32 = 32.;
const QUESTION: f32 = 30.;
/// From an edge of a question to its points.
const POINT: f32 = 11.;
/// Between a line and what it leads to.
const ARROW: f32 = 18.;
/// The attacks something follows, beside each other up to here.
const AFTER_WIDTH: f32 = 300.;
/// Between chips.
const GAP: f32 = 6.;
const ROW_GAP: f32 = 12.;
const COLUMN_GAP: f32 = 18.;
/// How far a question is from its first answer at most.
const QUESTION_REACH: f32 = 300.;
/// Between the parts that don't belong to each other.
const GROUP_GAP: f32 = 18.;
/// A narrower chart than this scrolls sideways.
const MIN_WIDTH: f32 = 640.;
const PADDING: f32 = 20.;
pub(in crate::app::inspector) const LINE_HEIGHT: f32 = 18.;
/// Room under the last row, so it can be moved out from under the circle.
const BOTTOM: f32 = 260.;

/// The part of the fight on screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(in crate::app::inspector) enum Part {
    /// One of the tree's states: the usual fight, or when something is so.
    State(usize),
    Specials,
    Follows,
}

impl Default for Part {
    fn default() -> Self {
        Self::State(0)
    }
}

/// The parts there are with `hp` left, and what they are called.
pub(super) fn parts(tree: &Tree, hp: f32) -> Vec<(Part, String)> {
    let states = (tree.states.iter().enumerate())
        .filter(|(_, state)| state.phases.iter().any(|phase| phase.contains(hp)))
        .map(|(index, state)| (Part::State(index), state.label()));
    let specials = (!tree.specials.is_empty()).then(|| (Part::Specials, "Special cases".into()));
    let follows = (!tree.follows(hp).is_empty()).then(|| (Part::Follows, "Follow-ups".into()));
    states.chain(specials).chain(follows).collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Level {
    Question,
    Answer,
    /// What it does once, when a phase begins, or a state it has to be in.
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
    /// The text before its numbers got names.
    pub raw: String,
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
    pub look: Look,
    pub what: What,
    pub chance: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum What {
    Act(u32),
    /// It picks no act, but may do something else.
    Nothing(Option<Idle>),
    /// What follows an attack, or that attack.
    Steps(Arc<[Step]>),
}

/// Which way the questions of a fight go.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Shape {
    /// Down, with what it picks beside each answer.
    Rows,
    /// To the side, with pictures of what it picks below each answer.
    Columns,
}

/// How things are called.
#[derive(Clone, Copy)]
pub(super) struct Words<'a> {
    /// The name of what it does, and whether there is a picture of it.
    pub chip: &'a dyn Fn(&What) -> (String, bool),
    /// A text of the fight, with the names of its numbers.
    pub text: &'a dyn Fn(&str) -> String,
}

/// A state's label without the words every one of them has.
pub(super) fn brief(label: &str) -> String {
    let Some(rest) = label.strip_prefix("When ") else {
        return label.to_owned();
    };
    let has = ["it has special ", "it has ", "it is in "];
    let one = |text: &&str| !text.contains([')', '(']);
    let lacks = rest
        .strip_prefix("not (")
        .and_then(|rest| rest.strip_suffix(')'));
    if let Some(lacks) = lacks.filter(one) {
        let what = has[..2].iter().find_map(|has| lacks.strip_prefix(has));
        return match what.filter(|what| !what.contains(" and ") && !what.contains(" or ")) {
            Some(what) => format!("No {what}"),
            None => format!("Not ({lacks})"),
        };
    }
    let rest = (has.iter().find_map(|has| rest.strip_prefix(has))).unwrap_or(rest);
    let mut chars = rest.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

/// Follow-ups are numbered in their plan: the steps behind the numbers.
type Chains = [Arc<[Step]>];

/// What it picks after the last answer.
pub(super) struct Row {
    pub rect: graph::Rect,
    /// The questions and answers on the way to it.
    pub path: Vec<usize>,
    place: Answers,
}

impl Row {
    pub fn contains(&self, angle: f32, distance: f32) -> bool {
        let Answers { side, from, to } = &self.place;
        (side.as_ref()).is_none_or(|side| side.contains(angle))
            && distance >= *from
            && to.is_none_or(|to| distance < to)
    }

    /// Whether what is drawn in `rect` is part of it.
    pub fn holds(&self, (x, y, w, h): graph::Rect) -> bool {
        let (left, top, width, height) = self.rect;
        let (x, y) = (x + w / 2., y + h / 2.);
        (left..=left + width).contains(&x) && (top..=top + height).contains(&y)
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

    /// A line for each of its limits, or nothing when it is anywhere.
    fn label(&self) -> Option<String> {
        let side = self.side.as_ref().filter(|side| !side.is_all_around());
        let far = (self.from > 0. || self.to.is_some()).then(|| {
            let (from, to) = (self.from, self.to);
            Where::Distance { from, to }.facts()
        });
        let facts: Vec<String> = far.into_iter().chain(side.map(Side::facts)).collect();
        (!facts.is_empty()).then(|| facts.join("\n"))
    }
}

/// A line that ends in an arrow, and the node it is lit with.
struct Line {
    points: Vec<[f32; 2]>,
    node: usize,
}

#[derive(Default)]
pub(super) struct Geometry {
    pub nodes: Vec<Node>,
    pub picks: Vec<Pick>,
    pub rows: Vec<Row>,
    lines: Vec<Line>,
    pub size: [f32; 2],
}

/// What a plan's acts are and what they are called.
#[derive(Clone, Copy)]
struct Kind<'a> {
    words: Words<'a>,
    /// For follow-ups.
    chains: Option<&'a Chains>,
}

/// A question's place in the chart.
struct Asked<'a> {
    at: (f32, f32),
    /// Its answers go below it instead of beside it.
    first: bool,
    /// How tall the line it is on is at least.
    lead: f32,
    path: &'a [usize],
}

/// A question with all that hangs from it, as columns.
struct Column {
    width: f32,
    height: f32,
    /// Where the line to it comes down.
    middle: f32,
}

struct Answer<'a> {
    text: String,
    here: Answers,
    then: Then<'a>,
}

/// What comes after an answer.
enum Then<'a> {
    Pick(&'a Range),
    Ask(Question<'a>),
}

struct Question<'a> {
    text: &'static str,
    answers: Vec<Answer<'a>>,
}

impl<'a> Question<'a> {
    fn new(so_far: &Answers, answers: &'a [(Where, Plan)]) -> Self {
        let text = match answers.first() {
            Some((Where::Side(_), _)) => "Angle",
            _ => "Distance",
        };
        let answers = answers.iter().map(|(place, plan)| {
            let here = so_far.and(place);
            Answer {
                text: place.facts(),
                then: match plan {
                    Plan::Pick(range) => Then::Pick(range),
                    Plan::Ask(answers) => Then::Ask(Question::new(&here, answers)),
                },
                here,
            }
        });
        Self {
            text,
            answers: answers.collect(),
        }
    }

    fn label_width(&self) -> f32 {
        (self.answers.iter())
            .map(|answer| text_width(&answer.text, 13.) + 4.)
            .fold(0., f32::max)
            .min(PLACE_WIDTH)
    }
}

impl Answer<'_> {
    /// How tall the first line of what comes after it is.
    fn lead(&self, width: f32) -> f32 {
        let own = text_height(&self.text, width).max(CHIP);
        match &self.then {
            Then::Ask(next) => {
                (next.answers.first()).map_or(own, |first| own.max(first.lead(next.label_width())))
            }
            Then::Pick(_) => own,
        }
    }
}

/// What it picks in `range`, with its odds.
fn picked(kind: Kind<'_>, range: &Range) -> Vec<(What, Option<f64>)> {
    let what = |act: u32| match kind.chains {
        Some(chains) => chains.get(act as usize).cloned().map(What::Steps),
        None => Some(What::Act(act)),
    };
    // After an attack it often just goes back to picking.
    let waits = kind.chains.is_none() && (range.acts.is_empty() || range.none > 0.01);
    (range.acts.iter())
        .filter_map(|(act, chance)| Some((what(*act)?, Some(*chance))))
        .chain(waits.then_some((What::Nothing(range.idle), Some(range.none))))
        .collect()
}

/// More than a few pictures go in two columns.
fn picture_columns(count: usize) -> usize {
    if count > 4 { 2 } else { 1 }
}

/// About how wide text of this size is in the font of the app.
pub(in crate::app::inspector) fn text_width(text: &str, size: f32) -> f32 {
    let units: f32 = (text.chars())
        .map(|c| match c {
            'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | '\'' | '|' | '!' => 0.3,
            '0'..='9' => 0.64,
            'f' | 't' | 'r' | ' ' | '(' | ')' | '-' => 0.4,
            'm' | 'w' | 'M' | 'W' | '%' | '→' => 0.92,
            c if c.is_uppercase() => 0.68,
            _ => 0.56,
        })
        .sum();
    (units * size).ceil()
}

/// Height of `text` wrapped to this width.
fn text_height(text: &str, width: f32) -> f32 {
    let mut lines = 0.;
    for line in text.split('\n') {
        lines += 1.;
        let mut used = 0.;
        for word in line.split_whitespace() {
            let word = text_width(word, 13.);
            if used > 0. && used + 5. + word > width {
                lines += 1.;
                used = 0.;
            }
            // A word longer than the line breaks in itself.
            lines += ((word / width.max(1.)).ceil() - 1.).max(0.);
            used += word + if used > 0. { 5. } else { 0. };
        }
    }
    lines * LINE_HEIGHT
}

/// Height of a box this wide with `text` wrapped in it.
pub(in crate::app::inspector) fn node_height(text: &str, width: f32) -> f32 {
    text_height(text, width - PADDING) + 14.
}

fn node_bottom((_, y, _, h): graph::Rect) -> f32 {
    y + h
}

/// How wide what it does is drawn: picture, name and odds.
pub(in crate::app::inspector) fn chip_width((name, picture): &(String, bool), chance: bool) -> f32 {
    let picture = if *picture { CHIP } else { 0. };
    let odds = if chance { ODDS_WIDTH } else { 0. };
    picture + 8. + (text_width(name, 12.) + 8.).min(NAME_WIDTH) + odds + 8.
}

/// The middle of a range, and a little into an open one.
pub(super) fn middle(from: f32, to: Option<f32>) -> f32 {
    to.map_or(from + 2., |to| (from + to) / 2.)
}

/// The middle of the first of the spans, which may wrap.
pub(super) fn middle_angle(side: &Side) -> Option<f32> {
    let (from, to) = side.spans.first().filter(|_| !side.is_all_around())?;
    Some((from + (to - from).rem_euclid(360.) / 2.).rem_euclid(360.))
}

impl Geometry {
    /// A node with its middle at `y`. Returns its number.
    fn node(&mut self, (x, y): (f32, f32), [w, h]: [f32; 2], text: String, level: Level) -> usize {
        self.nodes.push(Node {
            rect: (x, y - h / 2., w, h),
            raw: text.clone(),
            text,
            detail: None,
            level,
            place: None,
            special: None,
        });
        self.nodes.len() - 1
    }

    fn boxed(&mut self, at: (f32, f32), width: f32, text: String, level: Level) -> usize {
        let width = width.min(text_width(&text, 13.) + PADDING + 4.);
        let height = node_height(&text, width);
        self.node(at, [width, height], text, level)
    }

    fn right_of(&self, node: usize) -> [f32; 2] {
        let (x, y, w, h) = self.nodes[node].rect;
        [x + w + 4., y + h / 2.]
    }

    fn arrow(&mut self, points: Vec<[f32; 2]>, node: usize) {
        self.lines.push(Line { points, node });
    }

    /// Chips from `x`, `y` on, in as many lines as the width needs. Returns
    /// their height.
    fn chips(
        &mut self,
        at: (f32, f32),
        kind: Kind<'_>,
        picks: impl Iterator<Item = (What, Option<f64>)>,
    ) -> f32 {
        self.chips_until(self.size[0], at, kind, picks)
    }

    fn chips_until(
        &mut self,
        right: f32,
        (left, y): (f32, f32),
        kind: Kind<'_>,
        picks: impl Iterator<Item = (What, Option<f64>)>,
    ) -> f32 {
        let (mut x, mut top) = (left, 0.);
        for (what, chance) in picks {
            let width = chip_width(&(kind.words.chip)(&what), chance.is_some());
            if x > left && x + width > right {
                (x, top) = (left, top + CHIP + GAP);
            }
            self.picks.push(Pick {
                rect: (x, y + top, width, CHIP),
                look: Look::Chip,
                what,
                chance,
            });
            x += width + GAP;
        }
        top + CHIP
    }

    /// What it picks in one place. Returns the height.
    fn pick(&mut self, at: (f32, f32), kind: Kind<'_>, range: &Range) -> f32 {
        self.chips(at, kind, picked(kind, range).into_iter())
    }

    /// The same as pictures below each other. Returns the height.
    fn pictures(&mut self, (x, y): (f32, f32), picks: Vec<(What, Option<f64>)>) -> f32 {
        let columns = picture_columns(picks.len());
        let mut end = y;
        for (index, (what, chance)) in picks.into_iter().enumerate() {
            let (column, line) = (index % columns, index / columns);
            let height = if matches!(what, What::Nothing(_)) {
                CHIP
            } else {
                HEIGHT
            };
            let left = x + column as f32 * (WIDTH + GAP);
            let top = y + line as f32 * (HEIGHT + GAP);
            self.picks.push(Pick {
                rect: (left, top, WIDTH, height),
                look: Look::Picture,
                what,
                chance,
            });
            end = end.max(top + height);
        }
        end - y
    }

    /// A question with its answers beside each other below it, and what comes
    /// of each below that.
    fn columns(
        &mut self,
        (x, y): (f32, f32),
        path: &[usize],
        kind: Kind<'_>,
        question: &Question<'_>,
    ) -> Column {
        const LABEL_GAP: f32 = 4.;
        let width = text_width(question.text, 13.) + 2. * POINT + 8.;
        let at = (x, y + QUESTION / 2.);
        let check = self.node(at, [width, QUESTION], question.text.into(), Level::Question);
        let mut path = path.to_vec();
        path.push(check);
        let bus = y + QUESTION + 12.;
        let top = bus + ARROW;
        let answers = question.answers.iter();
        let sizes: Vec<[f32; 2]> = (answers.clone())
            .map(|answer| {
                let lines = answer.text.lines().map(|line| text_width(line, 13.) + 4.);
                let width = lines.fold(0., f32::max).min(PLACE_WIDTH);
                [width, text_height(&answer.text, width)]
            })
            .collect();
        let labels = sizes.iter().map(|size| size[1]).fold(0., f32::max);
        let below = top + labels + LABEL_GAP + ARROW;
        let (mut left, mut end, mut ends) = (x, below, Vec::new());
        let mut gap = 0.;
        for (answer, size) in answers.zip(sizes) {
            let node = self.node(
                (left, top + size[1] / 2.),
                size,
                answer.text.clone(),
                Level::Answer,
            );
            self.stand(node, &answer.here);
            let mut way = path.clone();
            way.push(node);
            let (column, next) = match &answer.then {
                Then::Pick(range) => {
                    let picks = picked(kind, range);
                    let columns = picture_columns(picks.len()) as f32;
                    let pictures = columns * (WIDTH + GAP) - GAP;
                    let width = pictures.max(size[0]);
                    let at = (left + (width - pictures) / 2., below);
                    let height = self.pictures(at, picks);
                    self.rows.push(Row {
                        rect: (left - 5., top - 5., width + 10., below + height - top + 10.),
                        path: way,
                        place: answer.here.clone(),
                    });
                    let middle = left + width / 2.;
                    let column = Column {
                        width,
                        height,
                        middle,
                    };
                    (column, node)
                }
                Then::Ask(next) => {
                    let check = self.nodes.len();
                    (self.columns((left, below), &way, kind, next), check)
                }
            };
            let middle = column.middle;
            self.nodes[node].rect.0 = (middle - size[0] / 2.).max(left);
            let from = [middle, top + size[1] + LABEL_GAP];
            self.arrow(vec![from, [middle, below - 5.]], next);
            ends.push((middle, node));
            gap = match answer.then {
                Then::Pick(_) => COLUMN_GAP,
                Then::Ask(_) => 3. * COLUMN_GAP,
            };
            left += column.width.max(size[0]) + gap;
            end = end.max(below + column.height);
        }
        let first = ends.first().map_or(x, |(middle, _)| *middle);
        let last = ends.last().map_or(x, |(middle, _)| *middle);
        // Over the middle of its answers, but where the chart starts to be read.
        let over = ((first + last) / 2.).min(first + QUESTION_REACH);
        let left_edge = (over - width / 2.).max(x);
        let middle = left_edge + width / 2.;
        self.nodes[check].rect.0 = left_edge;
        for (to, node) in ends {
            let start = [middle, y + QUESTION];
            self.arrow(vec![start, [middle, bus], [to, bus], [to, top - 5.]], node);
        }
        Column {
            width: (left - gap - x).max(width),
            height: end - y,
            middle,
        }
    }

    /// Pictures beside each other, in as many lines as they need. Returns the
    /// height.
    fn side_by_side(&mut self, y: f32, picks: Vec<(What, Option<f64>)>) -> f32 {
        let step = WIDTH + GAP;
        let fit = (((self.size[0] + GAP) / step) as usize).max(1);
        let mut used = 0.;
        for line in picks.chunks(fit) {
            let mut end = 0_f32;
            for (index, pick) in line.iter().enumerate() {
                let at = (index as f32 * step, y + used);
                end = end.max(self.pictures(at, vec![pick.clone()]));
            }
            used += end + GAP;
        }
        used - GAP
    }

    /// A question with its answers and what comes of them. Returns the height.
    fn ask(&mut self, asked: &Asked<'_>, kind: Kind<'_>, question: &Question<'_>) -> f32 {
        let (x, y) = asked.at;
        let width = text_width(question.text, 13.) + 2. * POINT + 8.;
        let size = [width, QUESTION];
        let middle = y + if asked.first { QUESTION } else { asked.lead } / 2.;
        let check = self.node((x, middle), size, question.text.into(), Level::Question);
        let mut path = asked.path.to_vec();
        path.push(check);
        let (start, mut top) = if asked.first {
            ([x + 16., y + QUESTION], y + QUESTION + ROW_GAP)
        } else {
            ([x + width, middle], y)
        };
        let trunk = if asked.first {
            x + 16.
        } else {
            x + width + 10.
        };
        let label_x = trunk + ARROW;
        let label_width = question.label_width();
        for (index, answer) in question.answers.iter().enumerate() {
            let Answer { text, here, then } = answer;
            let mut line = answer.lead(label_width);
            if index == 0 && !asked.first {
                line = line.max(asked.lead);
            }
            let size = [
                label_width.min(text_width(text, 13.) + 4.),
                text_height(text, label_width),
            ];
            let to = top + line / 2.;
            let node = self.node((label_x, to), size, text.clone(), Level::Answer);
            self.stand(node, here);
            self.arrow(
                vec![start, [trunk, start[1]], [trunk, to], [label_x - 5., to]],
                node,
            );
            let mut way = path.clone();
            way.push(node);
            let used = match then {
                Then::Pick(range) => {
                    let above = (line - CHIP) / 2.;
                    let at = (label_x + label_width + 12., top + above);
                    let used = (self.pick(at, kind, range) + above).max(line);
                    self.rows.push(Row {
                        rect: (
                            label_x - 4.,
                            top - 5.,
                            self.size[0] - label_x + 8.,
                            used + 10.,
                        ),
                        path: way,
                        place: here.clone(),
                    });
                    used
                }
                Then::Ask(next) => {
                    let next_x = label_x + label_width + ARROW + 10.;
                    let check = self.nodes.len();
                    let asked = Asked {
                        at: (next_x, top),
                        first: false,
                        lead: line,
                        path: &way,
                    };
                    let used = self.ask(&asked, kind, next);
                    self.arrow(vec![self.right_of(node), [next_x - 2., to]], check);
                    used
                }
            };
            top += used + ROW_GAP;
        }
        top - ROW_GAP - y
    }

    /// A click on this node puts you there.
    fn stand(&mut self, node: usize, here: &Answers) {
        let node = &mut self.nodes[node];
        node.detail = here.side.as_ref().map(Side::degrees);
        node.place = Some(Place {
            angle: here.side.as_ref().and_then(middle_angle),
            distance: (here.from > 0. || here.to.is_some()).then(|| middle(here.from, here.to)),
        });
    }

    /// What it does once, when a phase begins. Returns where it ends.
    fn begin(&mut self, y: f32, first: &First, kind: Kind<'_>) -> f32 {
        let raw = first.label();
        let label = (kind.words.text)(&raw);
        let height = node_height(&label, CAUSE_WIDTH).max(CHIP);
        let label = self.boxed((0., y + height / 2.), CAUSE_WIDTH, label, Level::First);
        self.nodes[label].raw = raw;
        let from = self.right_of(label);
        let x = from[0] + ARROW + 4.;
        self.arrow(vec![from, [x - 4., from[1]]], label);
        let used = match first.act {
            Some(act) => {
                let at = (x, y + (height - CHIP) / 2.);
                self.chips(at, kind, std::iter::once((What::Act(act), None)))
            }
            None => {
                let raw = first.describe();
                let text = (kind.words.text)(&raw);
                let width = self.size[0] - x;
                let used = node_height(&text, width);
                let does = self.boxed((x, y + height / 2.), width, text, Level::First);
                self.nodes[does].raw = raw;
                used
            }
        };
        y + height.max(used) + GROUP_GAP
    }

    fn fight(&mut self, phase: &Phase, kind: Kind<'_>, shape: Shape) -> f32 {
        let mut y = 0.;
        for first in &phase.first {
            y = self.begin(y, first, kind);
        }
        y + match phase.plan() {
            Plan::Pick(range) => {
                let used = match shape {
                    Shape::Rows => self.pick((0., y), kind, &range),
                    Shape::Columns => self.side_by_side(y, picked(kind, &range)),
                };
                self.rows.push(Row {
                    rect: (-6., y - 5., self.size[0] + 12., used + 10.),
                    path: Vec::new(),
                    place: Answers::default(),
                });
                used
            }
            Plan::Ask(answers) if shape == Shape::Columns => {
                let question = Question::new(&Answers::default(), &answers);
                let column = self.columns((0., y), &[], kind, &question);
                self.size[0] = self.size[0].max(column.width);
                column.height
            }
            Plan::Ask(answers) => {
                let asked = Asked {
                    at: (0., y),
                    first: true,
                    lead: QUESTION,
                    path: &[],
                };
                let question = Question::new(&Answers::default(), &answers);
                self.ask(&asked, kind, &question)
            }
        }
    }

    /// The moves that take over when one thing is different. Returns where
    /// they end.
    fn special_cases(&mut self, tree: &Tree, kind: Kind<'_>) -> f32 {
        let mut y = 0.;
        let next_x = CAUSE_WIDTH + ARROW + 8.;
        for (index, special) in tree.specials.iter().enumerate() {
            let raw = special.cause.label();
            let named = |cause: &Cause| (kind.words.text)(&cause.label());
            let mut text = named(&special.cause);
            let others: Vec<String> = special.or.iter().map(named).collect();
            let more = others.iter().filter(|other| **other != text).count();
            if more > 0 {
                text = format!("{text} (or {more} more)");
            }
            let acts = (special.acts.iter()).map(|(act, chance)| (What::Act(*act), Some(*chance)));
            let line = node_height(&text, CAUSE_WIDTH).max(CHIP);
            let used = self.chips((next_x, y + (line - CHIP) / 2.), kind, acts);
            let middle = y + line / 2.;
            let node = self.boxed((0., middle), CAUSE_WIDTH, text, Level::Special);
            self.nodes[node].raw = raw;
            self.nodes[node].special = Some(index);
            self.nodes[node].detail = (more > 0).then(|| others.join(", "));
            self.arrow(vec![self.right_of(node), [next_x - 4., middle]], node);
            y += used.max(line) + ROW_GAP;
        }
        y - ROW_GAP
    }

    /// What can follow which attacks. Returns where it ends.
    fn follow_ups(
        &mut self,
        tree: &Tree,
        follows: &[Follow],
        states: usize,
        words: Words<'_>,
    ) -> f32 {
        let mut y = 0.;
        let step = |attack: u32| {
            let goal = String::new();
            What::Steps([Step::Attack { anim: attack, goal }].into())
        };
        let kind = Kind {
            words,
            chains: None,
        };
        for follow in follows {
            let chains: Vec<Arc<[Step]>> = follow.chains.iter().cloned().map(Arc::from).collect();
            let first = self.picks.len();
            let after = follow.after.iter().map(|attack| (step(*attack), None));
            let attacks = self.chips_until(AFTER_WIDTH, (0., y), kind, after);
            let right = (self.picks[first..].iter())
                .filter(|pick| pick.rect.1 <= y)
                .map(|pick| pick.rect.0 + pick.rect.2)
                .fold(0., f32::max);
            let mut from = [right + 4., y + CHIP / 2.];
            let mut stated = y;
            // Only in some of the states: say in which.
            if follow.states.len() < states {
                let names = (follow.states.iter()).filter_map(|state| tree.states.get(*state));
                let names: Vec<String> = names
                    .map(|state| brief(&(words.text)(&state.label())))
                    .collect();
                let names = names.join(", ");
                let width = STATES_WIDTH;
                let x = AFTER_WIDTH + ARROW;
                // Its arrow comes in at the first line.
                let middle = y + node_height(&names, width).max(CHIP) / 2.;
                let node = self.boxed((x, middle), width, names, Level::First);
                self.arrow(vec![from, [x - 4., from[1]]], node);
                stated = node_bottom(self.nodes[node].rect);
                from = [self.right_of(node)[0], from[1]];
            }
            let kind = Kind {
                words,
                chains: Some(&chains),
            };
            let trunk = from[0].max(AFTER_WIDTH) + 10.;
            let x = trunk + ARROW;
            let mut top = y;
            for (place, range) in Answers::default().places(&follow.plan) {
                let text = place.label();
                let label = text.as_ref().map(|text| text_height(text, PLACE_WIDTH));
                let line = label.unwrap_or(CHIP).max(CHIP);
                let to = top + line / 2.;
                let size = [PLACE_WIDTH, label.unwrap_or_default()];
                let node = self.node((x, to), size, text.unwrap_or_default(), Level::Answer);
                self.arrow(
                    vec![from, [trunk, from[1]], [trunk, to], [x - 5., to]],
                    node,
                );
                let mut at = x;
                if label.is_some() {
                    self.stand(node, &place);
                    at += PLACE_WIDTH + 12.;
                }
                let used = self
                    .pick((at, top + (line - CHIP) / 2.), kind, range)
                    .max(line);
                self.rows.push(Row {
                    rect: (x - 4., top - 5., self.size[0] - x + 8., used + 10.),
                    path: vec![node],
                    place,
                });
                top += used + ROW_GAP;
            }
            y += (top - ROW_GAP - y).max(attacks).max(stated - y) + GROUP_GAP;
        }
        y - GROUP_GAP
    }

    /// One part of the fight with `hp` left, 0–1, as wide as it may be.
    pub fn new(
        tree: &Tree,
        hp: f32,
        width: f32,
        (part, shape): (Part, Shape),
        words: Words<'_>,
    ) -> Self {
        let width = width.max(MIN_WIDTH) - 12.;
        let mut out = Self {
            size: [width, 0.],
            ..Self::default()
        };
        let kind = Kind {
            words,
            chains: None,
        };
        let shown = |state: &State| state.phases.iter().any(|phase| phase.contains(hp));
        let end = match part {
            Part::State(index) => (tree.states.get(index))
                .and_then(|state| state.phases.iter().find(|phase| phase.contains(hp)))
                .map_or(0., |phase| out.fight(phase, kind, shape)),
            Part::Specials => out.special_cases(tree, kind),
            Part::Follows => {
                let states = tree.states.iter().filter(|state| shown(state)).count();
                out.follow_ups(tree, &tree.follows(hp), states, words)
            }
        };
        out.size = [out.size[0] + 12., end.max(0.) + BOTTOM];
        out
    }
}

/// The lines, with those on the way to where you stand on top, and the
/// shapes of the questions.
pub(super) fn connectors(
    geometry: Arc<Geometry>,
    lit: Vec<usize>,
    accent: u32,
    scale: f32,
) -> AnyElement {
    canvas(
        move |bounds, _, _| bounds,
        move |bounds, _, window, _| {
            let at = |[x, y]: [f32; 2]| bounds.origin + point(px(x * scale), px(y * scale));
            for on in [false, true] {
                let color = rgb(if on { accent } else { BORDER_STRONG.get() });
                let mut line = PathBuilder::stroke(px((1.5 * scale).max(0.5)));
                let mut heads = PathBuilder::fill();
                for Line { points, .. } in
                    (geometry.lines.iter()).filter(|line| lit.contains(&line.node) == on)
                {
                    let mut points = points.iter().copied();
                    let Some(mut tip) = points.next() else {
                        continue;
                    };
                    line.move_to(at(tip));
                    let mut before = tip;
                    for next in points {
                        line.line_to(at(next));
                        (before, tip) = (tip, next);
                    }
                    let [x, y] = tip;
                    let down = x == before[0] && y > before[1];
                    for (index, [along, across]) in
                        [[1., 0.], [-6., -3.5], [-6., 3.5]].into_iter().enumerate()
                    {
                        let corner = at(if down {
                            [x + across, y + along]
                        } else {
                            [x + along, y + across]
                        });
                        if index == 0 {
                            heads.move_to(corner);
                        } else {
                            heads.line_to(corner);
                        }
                    }
                    heads.close();
                }
                for path in [line.build(), heads.build()].into_iter().flatten() {
                    window.paint_path(path, color);
                }
            }
            let mut shapes = PathBuilder::fill();
            let questions = (geometry.nodes.iter()).filter(|node| node.level == Level::Question);
            for (x, y, w, h) in questions.map(|node| node.rect) {
                shapes.move_to(at([x, y + h / 2.]));
                for point in [
                    [x + POINT, y],
                    [x + w - POINT, y],
                    [x + w, y + h / 2.],
                    [x + w - POINT, y + h],
                    [x + POINT, y + h],
                ] {
                    shapes.line_to(at(point));
                }
                shapes.close();
            }
            if let Ok(path) = shapes.build() {
                window.paint_path(path, CHECK.rgb());
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        Geometry, LINE_HEIGHT, Level, Part, Shape, Tree, What, Words, brief, node_height, parts,
    };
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
            idle: None,
        }
    }

    fn side(from: f32, to: f32, ranges: Vec<Range>) -> Side {
        Side {
            spans: vec![(from, to)],
            ranges,
        }
    }

    fn chart(tree: &Tree, hp: f32, width: f32) -> Geometry {
        shaped(tree, hp, width, Shape::Rows)
    }

    fn shaped(tree: &Tree, hp: f32, width: f32, shape: Shape) -> Geometry {
        let words = Words {
            chip: &|_| ("Two slashes".to_owned(), true),
            text: &str::to_owned,
        };
        Geometry::new(tree, hp, width, (Part::State(0), shape), words)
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
        let geometry = chart(&tree(vec![all]), 1., 640.);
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

    fn assert_apart(geometry: &Geometry) {
        let nodes = geometry.nodes.iter().map(|node| node.rect);
        let rects: Vec<_> = nodes.chain(geometry.picks.iter().map(|p| p.rect)).collect();
        for (i, (ax, ay, aw, ah)) in rects.iter().enumerate() {
            assert!(*ax >= 0. && ax + aw <= geometry.size[0] && ay + ah <= geometry.size[1]);
            for (bx, by, bw, bh) in &rects[i + 1..] {
                assert!(ax + aw <= *bx || bx + bw <= *ax || ay + ah <= *by || by + bh <= *ay);
            }
        }
    }

    #[test]
    fn columns_go_down_with_every_pick_under_its_answer() {
        let near = || {
            vec![
                range(0., Some(5.), &[1, 2, 3, 4, 5, 6, 7]),
                range(5., None, &[2]),
            ]
        };
        let behind = vec![range(0., Some(5.), &[3]), range(5., None, &[4])];
        let sides = vec![side(315., 45., near()), side(45., 315., behind)];
        let tree = tree(vec![phase(0., 1., sides)]);
        let geometry = shaped(&tree, 1., 700., Shape::Columns);
        assert_apart(&geometry);
        let rows = chart(&tree, 1., 700.);
        assert_eq!(acts(&geometry), acts(&rows), "the same fight");
        assert_eq!(geometry.rows.len(), rows.rows.len());
        for pick in &geometry.picks {
            let holding = geometry.rows.iter().filter(|row| row.holds(pick.rect));
            assert_eq!(holding.count(), 1);
        }
        for row in &geometry.rows {
            let answer = geometry.nodes[*row.path.last().unwrap()].rect;
            assert!(row.holds(answer));
        }
    }

    #[test]
    fn one_column_is_enough_without_questions() {
        let acts: Vec<u32> = (1..=9).collect();
        let sides = vec![side(0., 360., vec![range(0., None, &acts)])];
        assert_apart(&shaped(
            &tree(vec![phase(0., 1., sides)]),
            1.,
            700.,
            Shape::Columns,
        ));
    }

    #[test]
    fn only_the_phase_it_is_in_is_shown() {
        let all_around = |act| vec![side(0., 360., vec![range(0., None, &[act])])];
        let tree = tree(vec![
            phase(0.5, 1., all_around(1)),
            phase(0., 0.5, all_around(2)),
        ]);
        assert_eq!(acts(&chart(&tree, 1., 700.)), [Some(1)]);
        assert_eq!(acts(&chart(&tree, 0.3, 700.)), [Some(2)]);
    }

    #[test]
    fn only_questions_that_matter_are_asked() {
        let levels = |sides| {
            let tree = tree(vec![phase(0., 1., sides)]);
            let geometry = chart(&tree, 1., 700.);
            geometry.nodes.iter().map(|n| n.level).collect::<Vec<_>>()
        };
        let near = |act| vec![range(0., None, &[act])];
        assert_eq!(levels(vec![side(0., 360., near(1))]), []);
        let sides = vec![side(315., 45., near(1)), side(45., 315., near(2))];
        assert_eq!(
            levels(sides),
            [Level::Question, Level::Answer, Level::Answer]
        );
    }

    #[test]
    fn a_range_without_acts_waits() {
        let empty = Range {
            none: 1.,
            ..range(0., None, &[])
        };
        let tree = tree(vec![phase(0., 1., vec![side(0., 360., vec![empty])])]);
        let geometry = chart(&tree, 1., 700.);
        assert_eq!(acts(&geometry), [None]);
        assert_eq!(geometry.picks[0].chance, Some(1.));
    }

    #[test]
    fn a_row_knows_where_you_have_to_stand() {
        let ranges = || vec![range(0., Some(5.), &[1]), range(5., None, &[2])];
        let behind = vec![range(0., Some(5.), &[3]), range(5., None, &[4])];
        let sides = vec![side(315., 45., ranges()), side(45., 315., behind)];
        let geometry = chart(&tree(vec![phase(0., 1., sides)]), 1., 700.);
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
    fn a_row_lights_the_questions_and_answers_on_the_way() {
        let ranges = || vec![range(0., Some(5.), &[1]), range(5., None, &[2])];
        let behind = vec![range(0., Some(5.), &[3]), range(5., None, &[4])];
        let sides = vec![side(315., 45., ranges()), side(45., 315., behind)];
        let geometry = chart(&tree(vec![phase(0., 1., sides)]), 1., 900.);
        for row in &geometry.rows {
            let levels = row.path.iter().map(|node| geometry.nodes[*node].level);
            let questions = levels.filter(|level| *level == Level::Question).count();
            assert_eq!((row.path.len(), questions), (4, 2));
        }
    }

    #[test]
    fn only_the_parts_there_are_with_this_hp_are_offered() {
        let mut tree = tree(vec![phase(0., 1., vec![])]);
        tree.states.push(State {
            when: vec![("guarding".into(), true)],
            phases: vec![phase(0., 0.5, vec![])],
        });
        assert_eq!(parts(&tree, 1.), [(Part::State(0), "Usually".into())]);
        let low = parts(&tree, 0.4);
        assert_eq!(low.len(), 2);
        assert_eq!(low[1].0, Part::State(1));
    }

    #[test]
    fn states_are_called_by_what_is_different() {
        assert_eq!(brief("Usually"), "Usually");
        assert_eq!(brief("When it is in mode 20"), "Mode 20");
        assert_eq!(brief("When it has special effect 18000"), "Effect 18000");
        assert_eq!(brief("When it has Scarlet bloom"), "Scarlet bloom");
        let without = brief("When not (it has special effect 20011410)");
        assert_eq!(without, "No effect 20011410");
        let both = "it has special effect 1 or you are guarding";
        assert_eq!(
            brief(&format!("When not ({both})")),
            format!("Not ({both})")
        );
        assert_eq!(brief("When you are guarding"), "You are guarding");
        assert_eq!(brief("After 3024"), "After 3024");
    }

    #[test]
    fn long_text_gets_more_lines() {
        assert_eq!(node_height("Front", 112.), node_height("Behind-left", 112.));
        assert!(node_height("Front-right or Behind-left", 112.) > node_height("Front", 112.));
        assert_eq!(
            node_height("a\nb", 112.) - node_height("a", 112.),
            LINE_HEIGHT
        );
        assert!(node_height(&"x".repeat(60), 112.) > node_height("x", 112.) * 2.);
    }

    #[test]
    fn answers_of_the_same_side_are_told_apart() {
        let near = |act| vec![range(0., None, &[act])];
        let sides = vec![
            side(15., 45., near(1)),
            side(45., 60., near(2)),
            side(60., 180., near(3)),
            side(180., 375., near(4)),
        ];
        let tree = tree(vec![phase(0., 1., sides)]);
        let chart = chart(&tree, 1., 700.);
        let answers = (chart.nodes.iter())
            .filter(|node| node.level == Level::Answer)
            .map(|node| &*node.text);
        assert_eq!(
            answers.collect::<Vec<_>>(),
            [
                "Angle start: 30\nAngle width: 30",
                "Angle start: 53\nAngle width: 15",
                "Angle start: 120\nAngle width: 120",
                "Angle start: 278\nAngle width: 195"
            ]
        );
    }

    #[test]
    fn wider_charts_have_more_tiles_in_a_row() {
        let acts: Vec<u32> = (1..=20).collect();
        let sides = vec![side(0., 360., vec![range(0., None, &acts)])];
        let tree = tree(vec![phase(0., 1., sides)]);
        let in_a_row = |width| {
            let geometry = chart(&tree, 1., width);
            (geometry.picks.iter())
                .filter(|pick| pick.rect.1 == 0.)
                .count()
        };
        assert!(in_a_row(1200.) > in_a_row(700.));
        assert_eq!(in_a_row(0.), in_a_row(640.));
    }
}
