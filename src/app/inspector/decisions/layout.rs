//! Where everything of a script page goes: as blocks, with "yes" to the right
//! and "no" below, or as a list that indents what an answer leads to.
use super::super::tree::{LINE_HEIGHT, chip_width, node_height, text_width};
use super::super::{graph::Rect, tiles::CHIP};
use veyveytool_inspector::fight::chart::{Action, Exit, Page, Step};
use veyveytool_inspector::fight::outline::{self, Item, Outline, inline, lines, outline};

/// How wide a question of the blocks gets before it wraps.
const ASK_WIDTH: f32 = 250.;
const ASK_HEIGHT: f32 = 32.;
/// Between a question and what "yes" leads to.
const ARROW: f32 = 46.;
const GAP: f32 = 6.;
/// Between what comes one after another.
const BELOW: f32 = 28.;
/// Where lines go in and out, from the left edge.
const SPINE: f32 = 20.;
/// Between lines that go down side by side.
const LANE: f32 = 14.;
const INDENT: f32 = 22.;
const NOTE_LINE: f32 = 17.;
const NOTE_WIDTH: f32 = 420.;
const MARGIN: f32 = 8.;
/// So many steps in a row that make it do nothing are put together.
const FOLDED: usize = 3;
const FOLD_WIDTH: f32 = 96.;
const FOLD_HEIGHT: f32 = 22.;
const STATE_WIDTH: f32 = 96.;
const STATE_HEIGHT: f32 = 26.;
const BACK_WIDTH: f32 = 130.;
/// Room for "else if" in front of a question.
const WORD: f32 = 44.;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(super) enum Style {
    Blocks,
    List,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Kind {
    /// With the word in front of it in a list.
    Ask {
        text: String,
        raw: String,
        word: Option<&'static str>,
    },
    Answer(bool),
    Else,
    /// An act and the weight or cooldown it gets.
    Act {
        act: u32,
        value: Option<String>,
    },
    /// What a step of the block makes it do.
    Does(usize),
    Note {
        text: String,
        raw: String,
    },
    /// Steps that only remember something, put together.
    Fold(Fold),
    /// What follows belongs to this state.
    State(usize),
    /// Goes on in another state, or `back` in one from further up.
    Go {
        state: usize,
        back: bool,
    },
    End,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Fold {
    pub steps: usize,
    /// The blocks they are in, the first one stands for all of them.
    pub blocks: Vec<usize>,
    pub text: String,
    pub open: bool,
}

pub(super) struct Node {
    pub rect: Rect,
    pub kind: Kind,
    pub block: usize,
}

pub(super) struct Line {
    pub points: Vec<[f32; 2]>,
    /// Which answer it starts from.
    pub answer: Option<bool>,
    pub arrow: bool,
}

pub(super) struct Layout {
    pub size: [f32; 2],
    pub nodes: Vec<Node>,
    pub lines: Vec<Line>,
}

/// How things are called, and whether there is a picture of them.
#[derive(Clone, Copy)]
pub(super) struct Words<'a> {
    pub act: &'a dyn Fn(u32) -> (String, bool),
    /// Nothing for a step that only gets a line of text.
    pub does: &'a dyn Fn(&Step) -> Option<(String, bool)>,
    pub text: &'a dyn Fn(&str) -> String,
    /// Whether the steps from this block on are shown one by one.
    pub open: &'a dyn Fn(usize) -> bool,
}

/// The weight or cooldown as it stands beside an act.
fn value(action: &Action) -> Option<(u32, Option<String>)> {
    match action {
        Action::Weight { act, value } => Some((*act, Some(outline::weight(*act, value)))),
        Action::Cooldown {
            act,
            seconds,
            during,
            ..
        } => {
            let (during, seconds) = (outline::plain(during), outline::plain(seconds));
            Some((*act, Some(format!("{during} for {seconds} s"))))
        }
        Action::Act(act) => Some((*act, None)),
        _ => None,
    }
}

/// A line that still has to reach what comes next.
struct Open {
    points: Vec<[f32; 2]>,
    answer: Option<bool>,
}

impl Open {
    fn at(&self) -> [f32; 2] {
        self.points.last().copied().unwrap_or_default()
    }

    fn to(&mut self, point: [f32; 2]) {
        if self.at() != point {
            self.points.push(point);
        }
    }
}

struct Builder<'a> {
    page: &'a Page,
    words: Words<'a>,
    style: Style,
    width: f32,
    /// Whether steps are put together here.
    folds: bool,
    nodes: Vec<Node>,
    lines: Vec<Line>,
}

/// Where a part of the chart ends, and the lines that leave it.
struct Region {
    right: f32,
    bottom: f32,
    open: Vec<Open>,
}

impl Builder<'_> {
    fn push(&mut self, rect: Rect, kind: Kind, block: usize) {
        self.nodes.push(Node { rect, kind, block });
    }

    fn is_chip(&self, step: &Step) -> bool {
        value(&step.action).is_some() || (self.words.does)(step).is_some()
    }

    /// Adds the steps of an item that makes it do nothing. False if it does
    /// something or goes somewhere else.
    fn is_quiet(&self, item: &Item, depth: usize, fold: &mut Fold) -> bool {
        let indent = "  ".repeat(depth);
        match item {
            Item::Do { block, steps } => {
                let all = &self.page.blocks[block].steps;
                if steps.iter().any(|step| self.is_chip(&all[*step])) {
                    return false;
                }
                for step in steps {
                    let text = (self.words.text)(&outline::says(&all[*step]));
                    fold.text += &format!("{indent}{text}\n");
                }
                fold.steps += steps.len();
                fold.blocks.push(*block);
                true
            }
            Item::Ask { block, yes, no } => {
                let Exit::Branch { condition, .. } = &self.page.blocks[block].exit else {
                    return false;
                };
                let asks = (self.words.text)(&inline(condition));
                fold.text += &format!("{indent}if {asks}\n");
                fold.steps += 1;
                fold.blocks.push(*block);
                let mut answers = yes.iter();
                if !answers.all(|item| self.is_quiet(item, depth + 1, fold)) {
                    return false;
                }
                if !no.is_empty() {
                    fold.text += &format!("{indent}else\n");
                }
                no.iter().all(|item| self.is_quiet(item, depth + 1, fold))
            }
            _ => false,
        }
    }

    /// How many of the first items make it do nothing, if they are worth
    /// putting together.
    fn quiet(&self, items: &[Item]) -> Option<(usize, Fold)> {
        if !self.folds {
            return None;
        }
        let mut fold = Fold {
            steps: 0,
            blocks: Vec::new(),
            text: String::new(),
            open: false,
        };
        let mut count = 0;
        for item in items {
            let mut more = fold.clone();
            if !self.is_quiet(item, 0, &mut more) {
                break;
            }
            fold = more;
            count += 1;
        }
        fold.blocks.dedup();
        fold.text.truncate(fold.text.trim_end().len());
        let first = *fold.blocks.first()?;
        fold.open = (self.words.open)(first);
        (fold.steps >= FOLDED).then_some((count, fold))
    }

    fn question(&self, block: usize) -> (String, String) {
        let Exit::Branch { condition, .. } = &self.page.blocks[&block].exit else {
            return Default::default();
        };
        // One below the other in a block, side by side in a list.
        let raw = match self.style {
            Style::Blocks => lines(condition).join("\n"),
            Style::List => inline(condition),
        };
        ((self.words.text)(&raw), raw)
    }

    /// The steps of a block from `at` on. Returns how wide and high they are.
    fn steps(
        &mut self,
        (x, y): (f32, f32),
        room: Option<f32>,
        block: usize,
        steps: &[usize],
    ) -> [f32; 2] {
        let page = self.page;
        let all = &page.blocks[&block].steps;
        let mut chips: Vec<(Kind, f32)> = Vec::new();
        let (mut top, mut right) = (0., 0_f32);
        let mut rest = steps.iter().copied().peekable();
        while let Some(index) = rest.next() {
            let step = &all[index];
            // An act that waits for several animations says which it is.
            let several = |cooling: u32| {
                let same = |index: &&usize| matches!(all[**index].action, Action::Cooldown { act, .. } if act == cooling);
                steps.iter().filter(same).count() > 1
            };
            let chip = match value(&step.action) {
                Some((act, value)) => {
                    let value = match (&step.action, value) {
                        (Action::Cooldown { animation, .. }, Some(value)) if several(act) => {
                            Some(format!("{value} after {animation}"))
                        }
                        (_, value) => value,
                    };
                    let odds = value.as_ref().map_or(0., |v| text_width(v, 12.) + 8.);
                    let width = chip_width(&(self.words.act)(act), false) + odds;
                    Some((Kind::Act { act, value }, width))
                }
                None => (self.words.does)(step).map(|words| {
                    let width = chip_width(&words, false);
                    (Kind::Does(index), width)
                }),
            };
            if let Some(chip) = chip {
                chips.push(chip);
                if (rest.peek()).is_some_and(|next| self.is_chip(&all[*next])) {
                    continue;
                }
                let width = (chips.iter()).fold(0_f32, |most, (_, width)| most.max(*width));
                let columns = match room {
                    Some(room) => ((room + GAP) / (width + GAP)).floor().max(1.) as usize,
                    None => match chips.len() {
                        ..=3 => 1,
                        4..=10 => 2,
                        _ => 3,
                    },
                };
                let count = chips.len();
                for (index, (kind, _)) in chips.drain(..).enumerate() {
                    let left = x + (index % columns) as f32 * (width + GAP);
                    let line = y + top + (index / columns) as f32 * (CHIP + GAP);
                    self.push((left, line, width, CHIP), kind, block);
                }
                let columns = columns.min(count) as f32;
                right = right.max(columns * (width + GAP) - GAP);
                top += count.div_ceil(columns as usize) as f32 * (CHIP + GAP);
            } else {
                let raw = outline::says(step);
                let text = (self.words.text)(&raw);
                let most = room.unwrap_or(NOTE_WIDTH);
                let width = (text_width(&text, 12.) + 8.).min(most);
                self.push(
                    (x, y + top, width, NOTE_LINE),
                    Kind::Note { text, raw },
                    block,
                );
                right = right.max(width);
                top += NOTE_LINE;
                // Not glued to pictures below it.
                if (rest.peek()).is_none_or(|next| self.is_chip(&all[*next])) {
                    top += GAP;
                }
            }
        }
        [right, (top - GAP).max(NOTE_LINE)]
    }

    /// The way to another state, with the attacks that wait there. Returns
    /// where it ends.
    fn go(&mut self, (x, y): (f32, f32), state: usize, back: bool) -> f32 {
        /// More attacks than these are seen in the state itself.
        const SHOWN: usize = 3;
        let page = self.page;
        let width = if back { BACK_WIDTH } else { STATE_WIDTH };
        self.push((x, y, width, CHIP), Kind::Go { state, back }, 0);
        let mut left = x + width;
        if back {
            return left;
        }
        let mut shown: Vec<String> = Vec::new();
        for (id, block) in page.blocks.iter().filter(|(_, block)| block.start == state) {
            for (index, step) in block.steps.iter().enumerate() {
                let Some(words) = (self.words.does)(step).filter(|(_, plays)| *plays) else {
                    continue;
                };
                if shown.len() == SHOWN || shown.contains(&words.0) {
                    continue;
                }
                let width = chip_width(&words, false);
                self.push((left, y, width, CHIP), Kind::Does(index), *id);
                left += width + GAP;
                shown.push(words.0);
            }
        }
        left
    }

    fn jump(&self, to: usize) -> Kind {
        let text = match &self.page.blocks.get(&to).map(|block| &block.exit) {
            Some(Exit::Branch { condition, .. }) => inline(condition),
            _ => format!("block {to}"),
        };
        let text = format!("Back to: {text}");
        Kind::Note {
            raw: text.clone(),
            text,
        }
    }

    fn connect(&mut self, open: Vec<Open>, [x, y]: [f32; 2]) {
        for mut line in open {
            let [from, _] = line.at();
            if (from - x).abs() > 0.5 {
                line.to([from, y - BELOW / 2.]);
                line.to([x, y - BELOW / 2.]);
            }
            line.to([x, y]);
            self.lines.push(Line {
                points: line.points,
                answer: line.answer,
                arrow: true,
            });
        }
    }

    /// `items` one below the other, from `x`, `y` on.
    fn blocks(&mut self, items: &[Item], (x, mut y): (f32, f32), mut open: Vec<Open>) -> Region {
        let mut right = x;
        let spine = x + SPINE;
        let mut bottom = y;
        // Up to here nothing is drawn, or everything one by one.
        let (mut folded, mut plain) = (0, 0);
        let folds = self.folds;
        for (index, item) in items.iter().enumerate() {
            if index < folded {
                continue;
            }
            if index > 0 {
                y = bottom + BELOW;
            }
            self.connect(std::mem::take(&mut open), [spine, y]);
            self.folds = folds && index >= plain;
            if let Some((count, fold)) = self.quiet(&items[index..]) {
                right = right.max(x + FOLD_WIDTH);
                bottom = y + FOLD_HEIGHT;
                let is_open = fold.open;
                self.fold((x, y), fold);
                open = vec![Open {
                    points: vec![[spine, bottom]],
                    answer: None,
                }];
                if !is_open {
                    folded = index + count;
                    continue;
                }
                plain = index + count;
                self.folds = false;
                y = bottom + BELOW;
                self.connect(std::mem::take(&mut open), [spine, y]);
            }
            match item {
                Item::Do { block, steps } => {
                    let [width, height] = self.steps((x, y), None, *block, steps);
                    right = right.max(x + width);
                    bottom = y + height;
                }
                Item::Jump { to } => {
                    let kind = self.jump(*to);
                    self.push((x, y, NOTE_WIDTH, NOTE_LINE), kind, *to);
                    right = right.max(x + NOTE_WIDTH);
                    bottom = y + NOTE_LINE;
                    self.folds = folds;
                    return self.region(right, bottom, Vec::new());
                }
                Item::State { state, .. } => {
                    self.push((x, y, STATE_WIDTH, STATE_HEIGHT), Kind::State(*state), 0);
                    right = right.max(x + STATE_WIDTH);
                    bottom = y + STATE_HEIGHT;
                }
                Item::Go { state, back } => {
                    let end = self.go((x, y), *state, *back);
                    self.folds = folds;
                    return self.region(right.max(end), y + CHIP, Vec::new());
                }
                Item::End => {
                    self.push((spine - 9., y, 18., 4.), Kind::End, 0);
                    self.folds = folds;
                    return self.region(right.max(spine + 9.), y + 4., Vec::new());
                }
                Item::Ask { .. } => {
                    let region = self.questions(item, (x, y));
                    right = right.max(region.right);
                    bottom = region.bottom;
                    open = region.open;
                    continue;
                }
            }
            open = vec![Open {
                points: vec![[spine, bottom]],
                answer: None,
            }];
        }
        self.folds = folds;
        Region {
            right,
            bottom,
            open,
        }
    }

    fn region(&self, right: f32, bottom: f32, open: Vec<Open>) -> Region {
        Region {
            right,
            bottom,
            open,
        }
    }

    /// A question, and those that "no" leads to right away.
    fn questions(&mut self, first: &Item, (x, mut y): (f32, f32)) -> Region {
        let spine = x + SPINE;
        let mut right = x;
        // Lines that go around what is below them.
        let mut around: Vec<Open> = Vec::new();
        let mut straight: Vec<Open> = Vec::new();
        let mut item = first;
        let mut bottom;
        loop {
            let Item::Ask { block, yes, no } = item else {
                unreachable!("only questions get here");
            };
            // What leads nowhere goes down.
            let (side, side_items, below) = if yes.is_empty() {
                (false, no, yes)
            } else {
                (true, yes, no)
            };
            let (text, raw) = self.question(*block);
            let longest = text.split('\n').map(|line| text_width(line, 13.));
            let width = (longest.fold(0., f32::max) + 34.).min(ASK_WIDTH);
            let height = (node_height(&text, width - 10.) - 4.).max(ASK_HEIGHT);
            let word = None;
            self.push((x, y, width, height), Kind::Ask { text, raw, word }, *block);
            let (enter, left) = (y + ASK_HEIGHT / 2., x + width + ARROW);
            self.push(
                (x + width + 6., enter - 15., 28., 14.),
                Kind::Answer(side),
                *block,
            );
            self.lines.push(Line {
                points: vec![[x + width, enter], [left, enter]],
                answer: Some(side),
                arrow: true,
            });
            let region = self.blocks(side_items, (left, y), Vec::new());
            right = right.max(region.right).max(x + width);
            bottom = region.bottom.max(y + height);
            for mut line in region.open {
                let [from, _] = line.at();
                line.to([from, bottom]);
                around.push(line);
            }
            let down = Open {
                points: vec![[spine, y + height]],
                answer: Some(!side),
            };
            if below.is_empty() {
                straight.push(down);
                break;
            }
            self.push(
                (spine + 5., y + height + 2., 28., 14.),
                Kind::Answer(!side),
                *block,
            );
            // They leave this row above the next one, along the right.
            for line in &mut around {
                let [from, at] = line.at();
                if at == bottom {
                    line.to([from, bottom + BELOW / 2. - 4.]);
                    line.to([f32::NAN, bottom + BELOW / 2. - 4.]);
                }
            }
            y = bottom + BELOW;
            match below.as_slice() {
                [next @ Item::Ask { .. }] => {
                    self.connect(vec![down], [spine, y]);
                    item = next;
                }
                _ => {
                    let region = self.blocks(below, (x, y), vec![down]);
                    right = right.max(region.right);
                    bottom = region.bottom;
                    straight.extend(region.open);
                    break;
                }
            }
        }
        // All of them in one lane beside everything they pass.
        let mut lane = false;
        for line in &mut around {
            for point in &mut line.points {
                if point[0].is_nan() {
                    point[0] = right + LANE;
                    lane = true;
                }
            }
        }
        right += if lane { LANE } else { 0. };
        straight.extend(around);
        for line in &mut straight {
            let [from, _] = line.at();
            line.to([from, bottom]);
        }
        self.region(right, bottom, straight)
    }

    fn fold(&mut self, (x, y): (f32, f32), fold: Fold) {
        let block = fold.blocks[0];
        self.push((x, y, FOLD_WIDTH, FOLD_HEIGHT), Kind::Fold(fold), block);
    }

    /// `items` as lines of a list. Returns where they end.
    fn list(&mut self, items: &[Item], x: f32, mut y: f32) -> f32 {
        let folds = self.folds;
        let mut rest = items;
        while !rest.is_empty() {
            let Some((count, fold)) = self.quiet(rest) else {
                y = self.list_item(&rest[0], x, y);
                rest = &rest[1..];
                continue;
            };
            let (quiet, after) = rest.split_at(count);
            let is_open = fold.open;
            self.fold((x, y), fold);
            y += FOLD_HEIGHT + GAP;
            if is_open {
                self.folds = false;
                for item in quiet {
                    y = self.list_item(item, x, y);
                }
                self.folds = folds;
            }
            rest = after;
        }
        y
    }

    fn list_item(&mut self, item: &Item, x: f32, mut y: f32) -> f32 {
        match item {
            Item::Do { block, steps } => {
                let room = self.width - x - MARGIN;
                let [_, height] = self.steps((x, y), Some(room), *block, steps);
                y + height + GAP + 2.
            }
            Item::Jump { to } => {
                let kind = self.jump(*to);
                self.push((x, y, self.width - x, NOTE_LINE), kind, *to);
                y + NOTE_LINE + GAP
            }
            Item::End => y,
            Item::State { state, inner } => {
                y += if y > MARGIN && !inner { BELOW } else { 0. };
                self.push((x, y, STATE_WIDTH, STATE_HEIGHT), Kind::State(*state), 0);
                y + STATE_HEIGHT + GAP
            }
            Item::Go { state, back } => {
                self.go((x, y), *state, *back);
                y + CHIP + GAP
            }
            Item::Ask { .. } => self.list_question(item, x, y),
        }
    }

    /// What an answer leads to, with a line down its side.
    fn answer(&mut self, items: &[Item], answer: bool, x: f32, y: f32) -> f32 {
        if !items.iter().any(|item| *item != Item::End) {
            let raw = if outline::ends(items) {
                "Ends"
            } else {
                "Nothing"
            };
            let (text, raw) = (raw.to_owned(), raw.to_owned());
            let rect = (x + INDENT, y, 80., NOTE_LINE);
            self.push(rect, Kind::Note { text, raw }, 0);
            return y + NOTE_LINE + GAP;
        }
        let bottom = self.list(items, x + INDENT, y);
        self.lines.push(Line {
            points: vec![[x + 6., y], [x + 6., bottom - GAP]],
            answer: Some(answer),
            arrow: false,
        });
        bottom
    }

    fn list_question(&mut self, first: &Item, x: f32, mut y: f32) -> f32 {
        let mut item = first;
        let mut word = "if";
        loop {
            let Item::Ask { block, yes, no } = item else {
                return y;
            };
            let (text, raw) = self.question(*block);
            // As wide as it needs, with the word in front of it.
            let need = text_width(&text, 13.) + WORD + 34.;
            let width = need.min(self.width - x - MARGIN);
            let height = node_height(&text, width - WORD).max(LINE_HEIGHT + 8.);
            let word_now = Some(word);
            self.push(
                (x, y, width, height),
                Kind::Ask {
                    text,
                    raw,
                    word: word_now,
                },
                *block,
            );
            y = self.answer(yes, true, x, y + height + 2.);
            match no.as_slice() {
                [] => return y + GAP,
                // Nothing comes after "yes": the rest is what "no" leads to.
                _ if outline::ends(yes) => return self.list(no, x, y + GAP),
                [next @ Item::Ask { .. }] => {
                    item = next;
                    word = "else if";
                }
                _ => {
                    self.push((x, y, WORD, LINE_HEIGHT + 4.), Kind::Else, *block);
                    return self.answer(no, false, x, y + LINE_HEIGHT + 6.) + GAP;
                }
            }
        }
    }
}

impl Layout {
    /// A list as wide as `width`; the blocks take what they need.
    pub fn new(page: &Page, style: Style, width: f32, words: Words<'_>) -> Self {
        let items: Outline = outline(page);
        let mut builder = Builder {
            page,
            words,
            style,
            width,
            folds: false,
            nodes: Vec::new(),
            lines: Vec::new(),
        };
        // Functions that only count and remember are about just that.
        let mut steps = page.blocks.values().flat_map(|block| &block.steps);
        builder.folds = steps.any(|step| builder.is_chip(step));
        let size = match style {
            Style::Blocks => {
                // Nothing leads into a state from the one above it.
                let parts =
                    items.chunk_by(|_, next| !matches!(next, Item::State { inner: false, .. }));
                let [mut right, mut bottom] = [0_f32, 0.];
                for part in parts {
                    let y = if bottom > 0. { bottom + 2. * BELOW } else { 0. };
                    let region = builder.blocks(part, (0., y), Vec::new());
                    right = right.max(region.right);
                    bottom = region.bottom;
                }
                [right + MARGIN, bottom + MARGIN]
            }
            Style::List => [width, builder.list(&items, 0., 0.) + MARGIN],
        };
        Self {
            size,
            nodes: builder.nodes,
            lines: builder.lines,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, Layout, Style, Words};
    use std::collections::BTreeMap;
    use veyveytool_inspector::fight::chart::{Action, Block, Condition, Exit, Id, Page, Step};

    /// Each block picks its own act; `exits` say where it goes on.
    fn page(exits: Vec<Exit>) -> Page {
        let block = |(id, exit): (usize, Exit)| {
            let step = Step {
                text: String::new(),
                action: Action::Weight {
                    act: id as u32,
                    value: "5".into(),
                },
            };
            let block = Block {
                id: Id { page: 0, block: id },
                start: id,
                end: id + 1,
                steps: vec![step],
                exit,
            };
            (id, block)
        };
        Page {
            function: String::new(),
            line: 0,
            entry: 0,
            blocks: exits.into_iter().enumerate().map(block).collect(),
        }
    }

    fn ask(yes: usize, no: usize) -> Exit {
        Exit::Branch {
            condition: Condition::Interrupt("INTERUPT_Shoot".into()),
            yes,
            no,
            tests: vec![],
        }
    }

    fn lay_out(exits: Vec<Exit>, style: Style) -> Layout {
        let words = Words {
            act: &|act| (act.to_string(), true),
            does: &|_| None,
            text: &str::to_owned,
            open: &|_| false,
        };
        Layout::new(&page(exits), style, 600., words)
    }

    fn acts(layout: &Layout) -> BTreeMap<u32, (f32, f32)> {
        let act = |node: &super::Node| match node.kind {
            Kind::Act { act, .. } => Some((act, (node.rect.0, node.rect.1))),
            _ => None,
        };
        layout.nodes.iter().filter_map(act).collect()
    }

    fn no_overlap(layout: &Layout) {
        let solid = |kind: &Kind| !matches!(kind, Kind::Answer(_));
        let nodes: Vec<_> = (layout.nodes.iter())
            .filter(|node| solid(&node.kind))
            .collect();
        for (index, a) in nodes.iter().enumerate() {
            for b in &nodes[index + 1..] {
                let ((ax, ay, aw, ah), (bx, by, bw, bh)) = (a.rect, b.rect);
                let apart = ax + aw <= bx || bx + bw <= ax || ay + ah <= by || by + bh <= ay;
                assert!(
                    apart,
                    "{:?} {:?} and {:?} {:?}",
                    a.kind, a.rect, b.kind, b.rect
                );
            }
        }
    }

    #[test]
    fn yes_goes_right_and_no_goes_down() {
        use Exit::{Goto, Return};
        let exits = vec![ask(1, 2), Goto(5), ask(3, 4), Goto(5), Goto(5), Return];
        let layout = lay_out(exits, Style::Blocks);
        no_overlap(&layout);
        let at = acts(&layout);
        assert!(at[&1].0 > at[&0].0 && at[&3].0 > at[&2].0);
        assert_eq!([at[&0].0, at[&2].0, at[&4].0, at[&5].0], [0.; 4]);
        assert!(at[&1].1 < at[&2].1 && at[&4].1 < at[&5].1);
        for line in &layout.lines {
            assert!(line.points.iter().flatten().all(|at| at.is_finite()));
        }
        // Everything meets at the last act: two answers and what is above it.
        let last = at[&5].1;
        let ends = layout.lines.iter().filter_map(|line| line.points.last());
        assert_eq!(ends.filter(|point| point[1] == last).count(), 3);
    }

    #[test]
    fn a_list_indents_only_what_an_answer_leads_to() {
        use Exit::{Goto, Return};
        let guard = vec![ask(1, 2), Return, ask(3, 4), Goto(4), Return];
        let layout = lay_out(guard, Style::List);
        no_overlap(&layout);
        let at = acts(&layout);
        assert_eq!([at[&0].0, at[&2].0, at[&4].0], [0.; 3]);
        assert!(at[&1].0 > 0. && at[&3].0 > 0.);
        assert!(at[&0].1 < at[&1].1 && at[&3].1 < at[&4].1);
    }

    #[test]
    fn steps_that_do_nothing_are_put_together() {
        use Exit::{Goto, Return};
        // Remembers something, asks and remembers again, then attacks twice.
        let mut page = page(vec![
            Goto(1),
            ask(2, 3),
            Goto(3),
            ask(4, 5),
            Goto(5),
            Return,
        ]);
        for block in [0, 1, 2] {
            let steps = &mut page.blocks.get_mut(&block).unwrap().steps;
            steps[0].text = format!("Set r{block}");
            steps[0].action = Action::Other;
        }
        for style in [Style::Blocks, Style::List] {
            let shown = |open: bool| {
                let words = Words {
                    act: &|act| (act.to_string(), true),
                    does: &|_| None,
                    text: &str::to_owned,
                    open: &|_| open,
                };
                Layout::new(&page, style, 600., words)
            };
            let count = |layout: &Layout, is: fn(&Kind) -> bool| {
                layout.nodes.iter().filter(|node| is(&node.kind)).count()
            };
            let ask: fn(&Kind) -> bool = |kind| matches!(kind, Kind::Ask { .. });
            let note: fn(&Kind) -> bool = |kind| matches!(kind, Kind::Note { .. });
            let layout = shown(false);
            no_overlap(&layout);
            let folds = layout.nodes.iter().filter_map(|node| match &node.kind {
                Kind::Fold(fold) => Some((fold.steps, fold.blocks.clone(), fold.open)),
                _ => None,
            });
            assert_eq!(folds.collect::<Vec<_>>(), [(4, vec![0, 1, 2], false)]);
            assert_eq!([count(&layout, ask), count(&layout, note)], [1, 0]);
            let layout = shown(true);
            no_overlap(&layout);
            assert_eq!([count(&layout, ask), count(&layout, note)], [2, 3]);
            assert_eq!(count(&layout, |kind| matches!(kind, Kind::Fold(_))), 1);
        }
    }
}
