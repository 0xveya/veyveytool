//! The pieces that stay over the game while the panel is closed.
use crate::arrange::{Area, Arrangement, Place, Side, unit};
use crate::draw::{Colors, cut, width_of};
use veyveytool_overlay::{Color, Frame, protocol as p};

const TEXT: f32 = 17.;
const LINE: f32 = 1.4;
const PADDING: f32 = 10.;
/// The least size, in pixels, that a screenshot can be read at.
const READABLE: f32 = 14.;
/// The size of a footer alone, and how far its outline reaches.
const SMALL: f32 = 14.;
const OUTLINE: f32 = 2.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Plain,
    Muted,
    Accent,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub label: String,
    /// On the right.
    pub value: String,
    pub tone: Tone,
}

impl Line {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            tone: Tone::Plain,
        }
    }

    pub fn toned(self, tone: Tone) -> Self {
        Self { tone, ..self }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub name: &'static str,
    /// Where it is until someone moves it.
    pub place: Place,
    /// Without any it only shows up while the pieces are arranged.
    pub lines: Vec<Line>,
    /// Along the bottom, over all columns. Without lines it's a small text with
    /// nothing behind it.
    pub footer: String,
    /// It can be moved, but always stays in sight: above everything else and
    /// large enough to be read.
    pub is_kept: bool,
}

pub(crate) struct Layout {
    pub whole: Area,
    size: f32,
    column: f32,
    per_column: usize,
}

#[cfg(test)]
impl Layout {
    pub fn size(&self) -> f32 {
        self.size
    }
}

impl Piece {
    /// Whether it's only shown while the pieces are arranged.
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.footer.is_empty()
    }

    fn is_bare(&self) -> bool {
        self.lines.is_empty() && !self.footer.is_empty()
    }

    pub(crate) fn place(&self, arrangement: &Arrangement) -> Place {
        *arrangement.pieces.get(self.name).unwrap_or(&self.place)
    }

    pub(crate) fn layout(&self, arrangement: &Arrangement, display: [f32; 2]) -> Layout {
        let place = self.place(arrangement);
        let text = if self.is_bare() { SMALL } else { TEXT };
        let mut size = text * place.scale() * unit(display);
        if self.is_kept {
            size = size.max(READABLE);
        }
        if self.is_bare() {
            let whole = [
                width_of(&self.footer, size) + 2. * OUTLINE,
                size + 2. * OUTLINE,
            ];
            let [x, y] = place.at(whole, display);
            return Layout {
                whole: Area::new(x, y, whole[0], whole[1]).sharp(),
                size,
                column: whole[0],
                per_column: 1,
            };
        }
        let pad = PADDING / TEXT * size;
        let line = size * LINE;
        let footers = usize::from(!self.footer.is_empty());
        let rows = self.lines.len().max(1);
        let most = ((display[1] * 0.8 - 2. * pad) / line) as usize;
        let per_column = rows.min(most.saturating_sub(footers).max(1));
        let columns = rows.div_ceil(per_column);
        let widths = self.lines.iter().map(|line| {
            let gap = if line.value.is_empty() { 0. } else { size };
            width_of(&line.label, size) + gap + width_of(&line.value, size)
        });
        let widest = widths.fold(width_of(self.name, size), f32::max);
        // In steps, so that it doesn't shake with every new number.
        let step = size;
        let widest = (widest / step).ceil() * step + 2. * pad;
        let room = display[0];
        let column = (widest.min(room / columns as f32))
            .max((width_of(&self.footer, size) + 2. * pad).min(room) / columns as f32);
        let whole = [
            column * columns as f32,
            line * (per_column + footers) as f32 + 2. * pad,
        ];
        let [x, y] = place.at(whole, display);
        Layout {
            whole: Area::new(x, y, whole[0], whole[1]).sharp(),
            size,
            column,
            per_column,
        }
    }

    pub(crate) fn draw(
        &self,
        frame: &mut Frame,
        arrangement: &Arrangement,
        display: [f32; 2],
        colors: &Colors,
    ) {
        let Layout {
            whole,
            size,
            column,
            per_column,
        } = self.layout(arrangement, display);
        if self.is_bare() {
            // Read on any picture, whatever the theme.
            let is_right = self.place(arrangement).x.side == Side::End;
            let (x, side) = if is_right {
                (whole.max[0] - OUTLINE, p::RIGHT)
            } else {
                (whole.min[0] + OUTLINE, 0)
            };
            let at = [x, whole.min[1] + OUTLINE];
            let ink = Color::WHITE.with_alpha(0xd8);
            frame.text_with(at, &self.footer, ink, size, side);
            return;
        }
        let pad = PADDING / TEXT * size;
        let line = size * LINE;
        let round = 6. / TEXT * size;
        frame.fill_rect(whole.min, whole.max, colors.back, round);
        if let Some(rainbow) = colors.rainbow {
            rainbow.around(frame, &whole, round, 2. / TEXT * size);
        }
        let name = [Line::new(self.name, "").toned(Tone::Muted)];
        let lines = if self.is_empty() {
            &name[..]
        } else {
            &self.lines[..]
        };
        for (at, row) in lines.iter().enumerate() {
            let left = whole.min[0] + pad + (at / per_column) as f32 * column;
            let right = left + column - 2. * pad;
            let y = whole.min[1] + pad + (at % per_column) as f32 * line + (line - size) / 2.;
            let ink = match row.tone {
                Tone::Plain => colors.ink,
                Tone::Muted => colors.muted,
                Tone::Accent => colors.accent,
            };
            let room = right - left;
            let gap = if row.value.is_empty() { 0. } else { size / 2. };
            let rest = room - gap - width_of(&row.label, size);
            let value = cut(&row.value, size, rest.max(room / 2.));
            let label = cut(&row.label, size, room - gap - width_of(&value, size));
            frame.text_with([left, y], &label, ink, size, p::PLAIN);
            if !value.is_empty() {
                let ink = match row.tone {
                    Tone::Accent => colors.accent,
                    _ => colors.muted,
                };
                frame.text_with([right, y], &value, ink, size, p::RIGHT | p::PLAIN);
            }
        }
        if !self.footer.is_empty() {
            let at = [whole.min[0] + pad, whole.max[1] - pad - (line + size) / 2.];
            frame.text_with(at, &self.footer, colors.accent, size, p::PLAIN);
        }
    }
}
