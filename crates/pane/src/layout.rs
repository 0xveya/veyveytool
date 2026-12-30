//! Where boxes go: rows, columns and blocks as in CSS, without wrapping, without
//! margins to the left and right, and without margins that collapse. Shares of a
//! length that comes from the content are only right for all of it.
use crate::style::Length;
use std::array::from_fn;
use veyveytool_pane_canvas::snap;

/// Of the values for each side.
pub const TOP: usize = 0;
pub const RIGHT: usize = 1;
pub const BOTTOM: usize = 2;
pub const LEFT: usize = 3;

/// The first and last side of each axis.
const SIDES: [(usize, usize); 2] = [(LEFT, RIGHT), (TOP, BOTTOM)];

/// The part of a style that says where a box goes and how large it is. Lengths
/// by axis are for the width and the height.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flow {
    pub is_flex: bool,
    pub is_column: bool,
    pub is_absolute: bool,
    pub centers_items: bool,
    pub centers_content: bool,
    pub grow: f32,
    pub is_rigid: bool,
    pub basis: Length,
    pub inset: [Length; 4],
    pub size: [Length; 2],
    pub min: [Length; 2],
    pub max: [Length; 2],
    /// Only above and below.
    pub margin: [f32; 4],
    pub padding: [f32; 4],
    pub border: f32,
    pub gap: f32,
    /// Whether content that is longer than the box isn't seen, for each axis.
    pub clips: [bool; 2],
}

type Size = [f32; 2];
type Known = [Option<f32>; 2];

fn both(size: Size) -> Known {
    size.map(Some)
}

impl Length {
    /// In pixels, inside of something this large.
    fn of(self, around: Option<f32>) -> Option<f32> {
        match self {
            Self::Auto => None,
            Self::Pixels(pixels) => Some(pixels),
            Self::Relative(share) => around.map(|around| around * share),
        }
    }

    fn scaled(self, scale: f32) -> Self {
        match self {
            Self::Pixels(pixels) => Self::Pixels(snap(pixels * scale)),
            other => other,
        }
    }
}

impl Flow {
    /// In pixels of the display.
    pub fn scaled(&self, scale: f32) -> Self {
        let whole = |pixels: f32| snap(pixels * scale);
        Self {
            basis: self.basis.scaled(scale),
            inset: self.inset.map(|side| side.scaled(scale)),
            size: self.size.map(|length| length.scaled(scale)),
            min: self.min.map(|length| length.scaled(scale)),
            max: self.max.map(|length| length.scaled(scale)),
            margin: self.margin.map(whole),
            padding: self.padding.map(whole),
            border: self.border_width(scale),
            gap: whole(self.gap),
            ..*self
        }
    }

    /// A border is at least one pixel of the display wide.
    pub fn border_width(&self, scale: f32) -> f32 {
        if self.border == 0. {
            0.
        } else {
            snap(self.border * scale).max(1.)
        }
    }

    /// How much padding and border an axis has.
    fn edges(&self) -> Size {
        SIDES.map(|(first, last)| self.padding[first] + self.padding[last] + self.border * 2.)
    }

    fn margins(&self) -> Size {
        SIDES.map(|(first, last)| self.margin[first] + self.margin[last])
    }

    /// Within what it may be at most and has to be at least. Its padding and
    /// border always fit.
    fn clamped(&self, axis: usize, length: f32, around: Known) -> f32 {
        let length = length.min(self.max[axis].of(around[axis]).unwrap_or(f32::MAX));
        length
            .max(self.min[axis].of(around[axis]).unwrap_or(0.))
            .max(self.edges()[axis])
    }

    /// How large it says it is.
    fn wanted(&self, axis: usize, around: Known) -> Option<f32> {
        let length = self.size[axis].of(around[axis])?;
        Some(self.clamped(axis, length, around))
    }
}

struct Placed {
    flow: Flow,
    children: Vec<usize>,
    /// Number of the text it is.
    text: Option<usize>,
    /// Relative to the box around it.
    at: Size,
    size: Size,
    measured: Vec<(Question, Size)>,
}

/// What the size of a box depends on.
#[derive(Clone, Copy, PartialEq)]
struct Question {
    /// Lengths that the box around it decided.
    known: Known,
    /// How large the inside of that is, as far as it has a size yet.
    around: Known,
    /// How wide it may be, without a width.
    room: Option<f32>,
    /// The axis whose length comes from the content whatever the style says.
    natural: Option<usize>,
}

/// Something in a row or column. The first length of all is along it.
struct Item {
    index: usize,
    flow: Flow,
    basis: f32,
    min: f32,
    max: f32,
    margin: Size,
    edges: f32,
    size: Size,
    is_done: bool,
}

/// Returns how large a text is that may be this wide.
pub type Measure<'a> = dyn FnMut(usize, Option<f32>) -> Size + 'a;

#[derive(Default)]
pub struct Tree {
    boxes: Vec<Placed>,
}

impl Tree {
    pub fn add(&mut self, flow: Flow, children: Vec<usize>, text: Option<usize>) -> usize {
        self.boxes.push(Placed {
            flow,
            children,
            text,
            at: [0.; 2],
            size: [0.; 2],
            measured: Vec::new(),
        });
        self.boxes.len() - 1
    }

    /// Where a box is in the one around it, and how large.
    pub fn place(&self, index: usize) -> (Size, Size) {
        let placed = &self.boxes[index];
        (placed.at, placed.size)
    }

    /// Lays out a box and all in it, inside of something `around` large.
    pub fn lay_out(&mut self, root: usize, around: Known, measure: &mut Measure) {
        let question = Question {
            known: [None; 2],
            around,
            room: around[0],
            natural: None,
        };
        self.boxes[root].size = self.fit(root, question, true, measure);
    }

    /// Returns the size of a box, and also puts all in it in place if it is the
    /// last question about it.
    fn fit(&mut self, index: usize, ask: Question, is_last: bool, measure: &mut Measure) -> Size {
        let this = &self.boxes[index];
        let known = this.measured.iter().find(|(known, _)| *known == ask);
        if let Some((_, size)) = known.filter(|_| !is_last) {
            return *size;
        }
        let (flow, text) = (this.flow, this.text);
        let own = flow.edges();
        let known = from_fn(|axis| {
            let wanted = || flow.wanted(axis, ask.around);
            let wanted = || wanted().filter(|_| ask.natural != Some(axis));
            let length = ask.known[axis].or_else(wanted);
            length.map(|length| length.max(own[axis]))
        });
        let size = match (known, text) {
            ([Some(width), Some(height)], _) if !is_last => [width, height],
            (_, Some(text)) => {
                let size = measure(text, known[0].or(ask.room));
                from_fn(|axis| known[axis].unwrap_or(size[axis]))
            }
            (_, None) => {
                let children = self.boxes[index].children.clone();
                let ask = Question { known, ..ask };
                let size = if flow.is_flex {
                    self.line(&flow, &children, ask, is_last, measure)
                } else {
                    self.block(&flow, &children, ask, is_last, measure)
                };
                if is_last {
                    self.place_absolute(&flow, &children, size, measure);
                }
                size
            }
        };
        if !is_last {
            self.boxes[index].measured.push((ask, size));
        }
        size
    }

    /// Puts a child where it stays, now that its size is known.
    fn put(&mut self, index: usize, at: Size, size: Size, measure: &mut Measure) {
        let ask = Question {
            known: both(size),
            around: both(size),
            room: None,
            natural: None,
        };
        self.fit(index, ask, true, measure);
        let placed = &mut self.boxes[index];
        (placed.at, placed.size) = (at, size);
    }

    fn in_flow(&self, children: &[usize]) -> Vec<(usize, Flow)> {
        let children = children
            .iter()
            .map(|child| (*child, self.boxes[*child].flow));
        children.filter(|(_, flow)| !flow.is_absolute).collect()
    }

    /// Children below each other, as wide as they can be.
    fn block(
        &mut self,
        flow: &Flow,
        children: &[usize],
        ask: Question,
        is_last: bool,
        measure: &mut Measure,
    ) -> Size {
        let own = flow.edges();
        let children = self.in_flow(children);
        let inner = [0, 1].map(|axis| ask.known[axis].map(|length| length - own[axis]));
        let width = ask.known[0].unwrap_or_else(|| {
            let room = ask.room.map(|room| (room - own[0]).max(0.));
            let ask = Question {
                known: [None; 2],
                around: inner,
                room,
                natural: None,
            };
            let widths = children.iter().map(|(child, flow)| {
                let [width, _] = self.fit(*child, ask, false, measure);
                flow.clamped(0, width, inner)
            });
            let widest = widths.fold(0., f32::max) + own[0];
            flow.clamped(0, widest, ask.around)
        });
        let inner = [Some(width - own[0]), inner[1]];
        let left = flow.border + flow.padding[LEFT];
        let mut y = flow.border + flow.padding[TOP];
        for (child, flow) in children {
            let wanted = flow.wanted(0, inner);
            let child_width = wanted.unwrap_or_else(|| flow.clamped(0, width - own[0], inner));
            let ask = Question {
                known: [Some(child_width), None],
                around: inner,
                room: inner[0],
                natural: None,
            };
            let [_, height] = self.fit(child, ask, false, measure);
            let height = flow.clamped(1, height, inner);
            y += flow.margin[TOP];
            if is_last {
                self.put(child, [left, y], [child_width, height], measure);
            }
            y += height + flow.margin[BOTTOM];
        }
        let height = y + flow.border + flow.padding[BOTTOM];
        let height = ask.known[1].unwrap_or_else(|| flow.clamped(1, height, ask.around));
        [width, height]
    }

    /// Children beside or below each other, that grow and shrink to fill it.
    fn line(
        &mut self,
        flow: &Flow,
        children: &[usize],
        ask: Question,
        is_last: bool,
        measure: &mut Measure,
    ) -> Size {
        let (along, across) = if flow.is_column { (1, 0) } else { (0, 1) };
        let own = flow.edges();
        let mut inner =
            [0, 1].map(|axis| ask.known[axis].map(|length| (length - own[axis]).max(0.)));
        // How wide something in a column may be.
        let room = inner[0].or(ask.room.map(|room| (room - own[0]).max(0.)));
        let room = room.filter(|_| flow.is_column);
        let children = self.in_flow(children);
        let gaps = flow.gap * children.len().saturating_sub(1) as f32;
        let mut items: Vec<Item> = Vec::new();
        for (index, child) in children {
            let margins = child.margins();
            let edges = child.edges()[along];
            let wanted = child.size[along].of(inner[along]);
            let max = child.max[along].of(inner[along]).unwrap_or(f32::MAX);
            let mut content = || {
                let mut known = [None; 2];
                known[across] = child.wanted(across, inner).or_else(|| {
                    let space = if flow.is_column { room } else { inner[1] };
                    let space = space.filter(|_| !flow.centers_items)?;
                    let space = (space - margins[across]).max(0.);
                    Some(child.clamped(across, space, inner))
                });
                let mut around = inner;
                around[along] = None;
                let ask = Question {
                    known,
                    around,
                    room,
                    natural: Some(along),
                };
                self.fit(index, ask, false, measure)[along]
            };
            let basis = match child.basis {
                Length::Auto => wanted,
                basis => basis.of(inner[along]),
            };
            let basis = basis.unwrap_or_else(&mut content).max(edges);
            let min = match child.min[along].of(inner[along]) {
                Some(min) => min,
                None if child.clips[along] => 0.,
                None => content().min(wanted.unwrap_or(f32::MAX)).min(max),
            };
            let min = min.max(edges);
            items.push(Item {
                index,
                flow: child,
                basis,
                min,
                max,
                margin: [margins[along], margins[across]],
                edges,
                size: [basis.min(max).max(min), 0.],
                is_done: false,
            });
        }

        let content = |items: &[Item]| {
            let lengths = items.iter().map(|item| item.size[0] + item.margin[0]);
            lengths.sum::<f32>() + gaps
        };
        let length = ask.known[along].unwrap_or_else(|| {
            let length = content(&items) + own[along];
            flow.clamped(along, length, ask.around)
        });
        let space = length - own[along];
        inner[along] = Some(space);
        let growing = content(&items) < space;
        stretch(&mut items, space - gaps, growing);

        for item in &mut items {
            let child = &item.flow;
            let mut known = [None; 2];
            known[along] = Some(item.size[0]);
            known[across] = child.wanted(across, inner);
            let ask = Question {
                known,
                around: inner,
                room,
                natural: None,
            };
            let breadth = self.fit(item.index, ask, false, measure)[across];
            item.size[1] = child.clamped(across, breadth, inner);
        }
        let breadth = ask.known[across].unwrap_or_else(|| {
            let breadths = items.iter().map(|item| item.size[1] + item.margin[1]);
            let breadth = breadths.fold(0., f32::max) + own[across];
            flow.clamped(across, breadth, ask.around)
        });
        let size = |lengths: Size| {
            if flow.is_column {
                [lengths[1], lengths[0]]
            } else {
                lengths
            }
        };
        if !is_last {
            return size([length, breadth]);
        }

        let free = if flow.centers_content {
            (space - content(&items)) / 2.
        } else {
            0.
        };
        let start = SIDES.map(|(first, _)| flow.border + flow.padding[first]);
        let mut place = start[along] + free;
        for item in items {
            let child = &item.flow;
            let before = [along, across].map(|axis| child.margin[SIDES[axis].0]);
            let space = breadth - own[across] - item.margin[1];
            let [length, mut breadth] = item.size;
            let mut down = start[across] + before[1];
            if flow.centers_items {
                down += (space - breadth) / 2.;
            } else if child.size[across] == Length::Auto {
                breadth = child.clamped(across, space, inner);
            }
            let at = size([place + before[0], down]);
            self.put(item.index, at, size([length, breadth]), measure);
            place += length + item.margin[0] + flow.gap;
        }
        size([length, breadth])
    }

    /// Puts what isn't in the flow inside of the border. Without a side it is
    /// where the content starts.
    fn place_absolute(
        &mut self,
        flow: &Flow,
        children: &[usize],
        size: Size,
        measure: &mut Measure,
    ) {
        let space = size.map(|length| length - flow.border * 2.);
        for &index in children {
            let child = self.boxes[index].flow;
            if !child.is_absolute {
                continue;
            }
            let inset = |axis: usize| {
                let (first, last) = SIDES[axis];
                [first, last].map(|side| child.inset[side].of(Some(space[axis])))
            };
            let known = [0, 1].map(|axis| {
                let between = || match inset(axis) {
                    [Some(first), Some(last)] => {
                        let length = space[axis] - first - last - child.margins()[axis];
                        Some(child.clamped(axis, length.max(0.), both(space)))
                    }
                    _ => None,
                };
                child.wanted(axis, both(space)).or_else(between)
            });
            let beside: f32 = inset(0).iter().flatten().sum();
            let ask = Question {
                known,
                around: both(space),
                room: Some((space[0] - beside).max(0.)),
                natural: None,
            };
            let fitted = self.fit(index, ask, false, measure);
            let size: Size = from_fn(|axis| child.clamped(axis, fitted[axis], both(space)));
            let at = from_fn(|axis| {
                let (first, last) = SIDES[axis];
                flow.border
                    + match inset(axis) {
                        [Some(before), _] => before + child.margin[first],
                        [None, Some(after)] => {
                            space[axis] - size[axis] - after - child.margin[last]
                        }
                        [None, None] => flow.padding[first] + child.margin[first],
                    }
            });
            self.put(index, at, size, measure);
        }
    }
}

/// Has the items share what is left of `space`, or what is missing, as far as
/// each of them may.
fn stretch(items: &mut [Item], space: f32, growing: bool) {
    let share = |item: &Item| {
        if growing {
            item.flow.grow
        } else {
            shrink(item)
        }
    };
    for item in &mut *items {
        let (basis, length) = (item.basis, item.size[0]);
        let is_over = if growing {
            basis > length
        } else {
            basis < length
        };
        item.is_done = is_over || share(item) == 0.;
    }
    while items.iter().any(|item| !item.is_done) {
        let used = items.iter().map(|item| {
            let length = if item.is_done {
                item.size[0]
            } else {
                item.basis
            };
            length + item.margin[0]
        });
        let free = space - used.sum::<f32>();
        let shares: f32 = items.iter().filter(|item| !item.is_done).map(share).sum();
        // How much more each got than it should have, to be as large as it has to.
        let more = items.iter_mut().map(|item| {
            if item.is_done {
                return 0.;
            }
            let wanted = item.basis + free * share(item) / shares;
            item.size[0] = wanted.min(item.max).max(item.min);
            item.size[0] - wanted
        });
        let more: Vec<f32> = more.collect();
        let total: f32 = more.iter().sum();
        for (item, more) in items.iter_mut().zip(more) {
            item.is_done |= if total > 0. {
                more > 0.
            } else if total < 0. {
                more < 0.
            } else {
                true
            };
        }
    }
}

fn shrink(item: &Item) -> f32 {
    if item.flow.is_rigid {
        0.
    } else {
        item.basis - item.edges
    }
}

#[cfg(test)]
mod tests {
    use super::{Flow, Length, Tree};
    use crate::style::relative;
    use taffy::prelude::*;

    /// Texts are this wide, in lines of ten.
    const TEXTS: [f32; 4] = [0., 30., 200., 1000.];

    fn measure(text: usize, width: Option<f32>) -> [f32; 2] {
        let whole = TEXTS[text];
        let lines = width.map_or(1., |width| (whole / width.max(1.)).ceil().max(1.));
        [width.map_or(whole, |width| whole.min(width)), lines * 10.]
    }

    fn style(flow: &Flow) -> Style {
        let base: Style = Style::DEFAULT;
        let of = |length| match length {
            Length::Auto => Dimension::AUTO,
            Length::Pixels(pixels) => Dimension::length(pixels),
            Length::Relative(share) => Dimension::percent(share),
        };
        let or_auto = |length| match length {
            Length::Auto => LengthPercentageAuto::AUTO,
            Length::Pixels(pixels) => LengthPercentageAuto::length(pixels),
            Length::Relative(share) => LengthPercentageAuto::percent(share),
        };
        let sizes = |[width, height]: [Length; 2]| (of(width), of(height));
        let limits = |[width, height]: [Length; 2]| (or_auto(width), or_auto(height));
        let sides = |[top, right, bottom, left]: [f32; 4]| Rect {
            left: LengthPercentage::length(left),
            right: LengthPercentage::length(right),
            top: LengthPercentage::length(top),
            bottom: LengthPercentage::length(bottom),
        };
        let [top, right, bottom, left] = flow.inset.map(or_auto);
        let clip = |clips| {
            if clips {
                taffy::Overflow::Hidden
            } else {
                taffy::Overflow::Visible
            }
        };
        let (width, height) = sizes(flow.size);
        let (least_width, least_height) = limits(flow.min);
        let (most_width, most_height) = limits(flow.max);
        Style {
            display: if flow.is_flex {
                Display::Flex
            } else {
                Display::Block
            },
            flex_direction: if flow.is_column {
                FlexDirection::Column
            } else {
                FlexDirection::Row
            },
            position: if flow.is_absolute {
                Position::Absolute
            } else {
                Position::Relative
            },
            align_items: if flow.centers_items {
                AlignItems::CENTER
            } else {
                base.align_items
            },
            justify_content: if flow.centers_content {
                JustifyContent::CENTER
            } else {
                base.justify_content
            },
            flex_grow: flow.grow,
            flex_shrink: if flow.is_rigid { 0. } else { 1. },
            flex_basis: of(flow.basis),
            inset: Rect {
                left,
                right,
                top,
                bottom,
            },
            size: Size { width, height },
            min_size: Size {
                width: least_width,
                height: least_height,
            },
            max_size: Size {
                width: most_width,
                height: most_height,
            },
            margin: Rect {
                left: zero(),
                right: zero(),
                top: LengthPercentageAuto::length(flow.margin[super::TOP]),
                bottom: LengthPercentageAuto::length(flow.margin[super::BOTTOM]),
            },
            padding: sides(flow.padding),
            border: sides([flow.border; 4]),
            gap: Size {
                width: LengthPercentage::length(flow.gap),
                height: LengthPercentage::length(flow.gap),
            },
            overflow: taffy::Point {
                x: clip(flow.clips[0]),
                y: clip(flow.clips[1]),
            },
            ..base
        }
    }

    /// Numbers that only look random.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, sides: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) % sides
        }

        fn one_in(&mut self, sides: u64) -> bool {
            self.below(sides) == 0
        }

        fn pixels(&mut self, most: u64) -> f32 {
            self.below(most) as f32
        }

        /// A box as setup might have it. `known` says which lengths of the one
        /// around it don't come from its content.
        fn flow(&mut self, parent: &Flow, known: [bool; 2]) -> (Flow, [bool; 2]) {
            let mut flow = Flow {
                is_flex: self.one_in(2),
                is_column: self.one_in(2),
                is_absolute: self.one_in(6),
                centers_items: self.one_in(3),
                centers_content: self.one_in(3),
                is_rigid: self.one_in(3),
                clips: [self.one_in(5), self.one_in(5)],
                ..Flow::default()
            };
            let along = usize::from(parent.is_column);
            if parent.is_flex && known[along] && self.one_in(3) {
                (flow.grow, flow.is_rigid, flow.basis) = (1., false, relative(0.));
            }
            let mut are_known = [false; 2];
            for axis in [0, 1] {
                let is_known = known[axis] || flow.is_absolute;
                flow.size[axis] = match self.below(5) {
                    0 => Length::Pixels(40. + self.pixels(200)),
                    1 if is_known => relative(1.),
                    2 if is_known => relative(0.4),
                    _ => Length::Auto,
                };
                if self.one_in(5) {
                    flow.min[axis] = Length::Pixels(0.);
                }
                if self.one_in(5) && is_known {
                    flow.max[axis] = relative(1.);
                }
                // What shares the space of a line has no length of its own there.
                if flow.grow > 0. && axis == along {
                    flow.size[axis] = Length::Auto;
                }
                are_known[axis] = flow.size[axis] != Length::Auto;
            }
            if !flow.is_absolute {
                are_known[0] |= known[0] && !parent.is_flex;
                are_known[along] |= flow.grow > 0.;
                are_known[1 - along] |= known[1 - along] && parent.is_flex && !parent.centers_items;
            }
            if parent.is_flex && !flow.is_absolute {
                for side in [super::TOP, super::BOTTOM] {
                    flow.margin[side] = self.pixels(3) * 5.;
                }
            }
            if flow.is_absolute {
                let sides = [0, 1].map(|axis| {
                    let (first, last) = super::SIDES[axis];
                    if self.one_in(3) { last } else { first }
                });
                for side in sides {
                    flow.inset[side] = Length::Pixels(self.pixels(30));
                }
                if self.one_in(3) {
                    flow.inset = [Length::Pixels(4.); 4];
                    are_known = [true; 2];
                }
            }
            // taffy doesn't always keep room for the padding, as CSS does.
            let is_squeezed =
                parent.is_flex && (flow.clips != [false; 2] || flow.min != [Length::Auto; 2]);
            if !is_squeezed {
                flow.padding = [1, 2, 3, 4].map(|most| self.pixels(most * 4));
                flow.border = self.pixels(3);
            }
            flow.gap = self.pixels(8);
            (flow, are_known)
        }

        fn tree(
            &mut self,
            ours: &mut Tree,
            theirs: &mut TaffyTree<usize>,
            all: &mut Vec<(usize, NodeId)>,
            (flow, known): (Flow, [bool; 2]),
            depth: usize,
        ) -> (usize, NodeId) {
            let mut children = Vec::new();
            for _ in 0..self.below(if depth == 0 { 1 } else { 4 }) {
                children.push(if self.one_in(3) {
                    let text = self.below(TEXTS.len() as u64) as usize;
                    let flow = Flow::default();
                    let node = theirs
                        .new_leaf_with_context(style(&flow), text)
                        .expect("a leaf");
                    let both = (ours.add(flow, Vec::new(), Some(text)), node);
                    all.push(both);
                    both
                } else {
                    let child = self.flow(&flow, known);
                    self.tree(ours, theirs, all, child, depth - 1)
                });
            }
            let (own, their): (Vec<_>, Vec<_>) = children.into_iter().unzip();
            let node = theirs
                .new_with_children(style(&flow), &their)
                .expect("a box");
            let both = (ours.add(flow, own, None), node);
            all.push(both);
            both
        }
    }

    fn same(seed: u64, depth: usize) -> bool {
        let mut dice = Dice(seed);
        let (mut ours, mut theirs, mut all) = (Tree::default(), TaffyTree::new(), Vec::new());
        theirs.disable_rounding();
        let mut root = Flow {
            size: [relative(1.); 2],
            ..dice.flow(&Flow::default(), [true; 2]).0
        };
        (root.is_absolute, root.inset) = (false, [Length::Auto; 4]);
        let (own, their) = dice.tree(&mut ours, &mut theirs, &mut all, (root, [true; 2]), depth);
        ours.lay_out(own, [Some(440.), Some(540.)], &mut measure);
        let space = Size {
            width: length(440.),
            height: length(540.),
        };
        let laid_out = theirs.compute_layout_with_measure(their, space, |input, _, text, style| {
            taffy::compute_leaf_layout(
                input,
                style,
                |_, _| 0.,
                |known, space| {
                    let Some(text) = text else { return Size::ZERO };
                    let width = known.width.or(space.width.into_option());
                    let [width, height] = measure(*text, width);
                    Size { width, height }
                },
            )
        });
        laid_out.expect("a layout");
        let is_squeezed = all.iter().any(|(own, their)| {
            let layout = theirs.layout(*their).expect("a place");
            let [width, height] = ours.boxes[*own].flow.edges();
            layout.size.width < width || layout.size.height < height
        });
        if is_squeezed {
            return true;
        }
        let wrong = all.iter().find(|(own, their)| {
            let ([x, y], [width, height]) = ours.place(*own);
            let layout = theirs.layout(*their).expect("a place");
            let their = [
                layout.location.x,
                layout.location.y,
                layout.size.width,
                layout.size.height,
            ];
            let own = [x, y, width, height];
            own.iter()
                .zip(their)
                .any(|(own, their)| (own - their).abs() > 0.02)
        });
        if let Some((own, their)) = wrong {
            println!(
                "seed {seed}: box {own} is at {:?} instead of {:?}",
                ours.place(*own),
                theirs.layout(*their)
            );
            for (index, placed) in ours.boxes.iter().enumerate() {
                println!(
                    "{index}: {:?} {:?} {:?}",
                    placed.children, placed.text, placed.flow
                );
            }
        }
        wrong.is_none()
    }

    /// Against the layout that GPUI has.
    #[test]
    fn boxes_are_where_taffy_puts_them() {
        for depth in 1..5 {
            for seed in 0..2000 {
                assert!(same(seed, depth), "{depth}");
            }
        }
    }
}
