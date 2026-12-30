//! Where everything of the panel is, and how it's drawn.
use crate::{Focus, Page, Panel, Row};
use veyveytool_overlay::{Color, Frame, protocol as p};
use veyveytool_theme::{Color as Rgb, Palette};

/// Sizes in a game that is 1080 pixels high.
const LEFT: f32 = 48.;
const TOP: f32 = 120.;
const BOTTOM: f32 = 60.;
const WIDTH: f32 = 560.;
const PADDING: f32 = 16.;
const TABS: f32 = 40.;
const ROW: f32 = 44.;
const TITLE: f32 = 38.;
const BUTTONS: f32 = 44.;
const GAP: f32 = 8.;
const TEXT: f32 = 20.;
const SMALL: f32 = 17.;
const ROUND: f32 = 8.;

/// What everything is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    back: Color,
    /// Behind the row that has the focus, and other buttons than the first.
    raised: Color,
    /// A switch that's off.
    off: Color,
    ink: Color,
    muted: Color,
    accent: Color,
    on_accent: Color,
    error: Color,
}

impl From<&Palette> for Colors {
    fn from(palette: &Palette) -> Self {
        let color = |Rgb(color): Rgb| {
            let [_, r, g, b] = color.to_be_bytes();
            Color::rgb(r, g, b)
        };
        Self {
            // The game can be seen through it a little.
            back: color(palette.background).with_alpha(0xf0),
            raised: color(palette.popup),
            off: color(palette.surface.mix(palette.text, 0.2)),
            ink: color(palette.text),
            muted: color(palette.muted),
            accent: color(palette.accent),
            on_accent: color(palette.on_accent),
            error: color(palette.bad),
        }
    }
}

/// A place the mouse can click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Spot {
    Tab(usize),
    Focus(Focus),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Area {
    min: [f32; 2],
    max: [f32; 2],
}

impl Area {
    fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            min: [x, y],
            max: [x + width, y + height],
        }
    }

    fn has(&self, at: [f32; 2]) -> bool {
        (0..2).all(|axis| (self.min[axis]..self.max[axis]).contains(&at[axis]))
    }

    /// Where text of this size starts so that it's in the middle from top to
    /// bottom.
    fn line(&self, size: f32) -> f32 {
        (self.min[1] + self.max[1] - size) / 2.
    }

    fn middle(&self) -> [f32; 2] {
        [0, 1].map(|axis| (self.min[axis] + self.max[axis]) / 2.)
    }
}

pub(crate) struct Layout {
    scale: f32,
    whole: Area,
    tabs: Vec<Area>,
    /// Only the rows in sight, each with its place in the page.
    rows: Vec<(usize, Area)>,
    buttons: Vec<Area>,
    /// Whether there are rows above and below the ones in sight.
    more: [bool; 2],
}

impl Layout {
    pub(crate) fn at(&self, at: [f32; 2]) -> Option<Spot> {
        let tab = self.tabs.iter().position(|area| area.has(at));
        let row = self.rows.iter().find(|(_, area)| area.has(at));
        let button = self.buttons.iter().position(|area| area.has(at));
        (tab.map(Spot::Tab))
            .or_else(|| row.map(|(row, _)| Spot::Focus(Focus::Row(*row))))
            .or_else(|| button.map(|button| Spot::Focus(Focus::Button(button))))
    }
}

pub(crate) fn middle(display: [f32; 2]) -> [f32; 2] {
    display.map(|side| side / 2.)
}

/// About how wide text gets. Only the game's side can measure it, and it's
/// close enough to leave room.
fn width_of(text: &str, size: f32) -> f32 {
    let share = |c: char| match c {
        'i' | 'l' | 'j' | 'I' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' => 0.28,
        ' ' | 't' | 'f' | 'r' | '(' | ')' | '-' | '/' => 0.38,
        'm' | 'w' | 'M' | 'W' | '%' | '@' => 0.88,
        c if c.is_uppercase() => 0.7,
        _ => 0.59,
    };
    text.chars().map(share).sum::<f32>() * size
}

/// The start of a text that fits.
fn cut(text: &str, size: f32, room: f32) -> String {
    if width_of(text, size) <= room {
        return text.to_owned();
    }
    let mut cut: String = text.to_owned();
    while !cut.is_empty() && width_of(&cut, size) + size * 0.8 > room {
        cut.pop();
    }
    format!("{}…", cut.trim_end())
}

fn height_of<A>(row: &Row<A>) -> f32 {
    match row {
        Row::Title(_) => TITLE,
        _ => ROW,
    }
}

fn rows_in<A>(page: &Page<A>, focus: Option<Focus>, room: f32) -> (std::ops::Range<usize>, f32) {
    let heights: Vec<f32> = page.rows.iter().map(height_of).collect();
    let total: f32 = heights.iter().sum();
    if total <= room {
        return (0..heights.len(), total);
    }
    // The focused row stays in the middle until an end is reached.
    let focused = match focus {
        Some(Focus::Row(row)) => row,
        Some(Focus::Button(_)) => heights.len(),
        None => 0,
    };
    let above: f32 = heights.iter().take(focused).sum();
    let wanted = (above - (room - ROW) / 2.).clamp(0., total - room);
    let mut from = 0;
    let mut hidden = 0.;
    while hidden < wanted {
        hidden += heights[from];
        from += 1;
    }
    let mut to = from;
    let mut used = 0.;
    while to < heights.len() && used + heights[to] <= room {
        used += heights[to];
        to += 1;
    }
    (from..to, used)
}

pub(crate) fn layout<A>(panel: &Panel<A>, display: [f32; 2]) -> Layout {
    // Small windows still get text that can be read.
    let scale = (display[1] / 1080.).max(0.66);
    let page = panel.pages.get(panel.page);
    let has_buttons = page.is_some_and(|page| !page.buttons.is_empty());
    let below = if has_buttons { PADDING + BUTTONS } else { 0. };
    let fixed = PADDING * 3. + TABS + below;
    let room = (display[1] / scale - TOP - BOTTOM - fixed).max(ROW);
    let (shown, used) = match page {
        Some(page) => rows_in(page, panel.focus, room),
        None => (0..0, 0.),
    };
    let s = |value: f32| value * scale;
    let inner = LEFT + PADDING;
    let inside = WIDTH - 2. * PADDING;

    let mut x = inner;
    let tabs = (panel.pages.iter())
        .map(|page| {
            let width = width_of(page.name, TEXT) + 28.;
            let area = Area::new(s(x), s(TOP + PADDING), s(width), s(TABS));
            x += width + 4.;
            area
        })
        .collect();

    let mut y = TOP + 2. * PADDING + TABS;
    let count = page.map_or(0, |page| page.rows.len());
    let rows = (page.iter())
        .flat_map(|page| page.rows.iter().enumerate())
        .skip(shown.start)
        .take(shown.len())
        .map(|(at, row)| {
            let height = height_of(row);
            let area = Area::new(s(inner), s(y), s(inside), s(height));
            y += height;
            (at, area)
        })
        .collect();

    let y = TOP + 3. * PADDING + TABS + used;
    // What the texts leave free is shared evenly.
    let texts: Vec<_> = (page.iter())
        .flat_map(|page| &page.buttons)
        .map(|button| width_of(&button.label, TEXT))
        .collect();
    let count_of = texts.len().max(1) as f32;
    let free = inside - GAP * (count_of - 1.) - texts.iter().sum::<f32>();
    let mut x = inner;
    let buttons = (texts.iter())
        .map(|text| {
            let width = text + free / count_of;
            let area = Area::new(s(x), s(y), s(width), s(BUTTONS));
            x += width + GAP;
            area
        })
        .collect();
    Layout {
        scale,
        whole: Area::new(s(LEFT), s(TOP), s(WIDTH), s(fixed + used)),
        tabs,
        rows,
        buttons,
        more: [shown.start > 0, shown.end < count],
    }
}

impl<A> Panel<A> {
    /// Draws the panel over a game of this size.
    pub fn draw(&self, frame: &mut Frame, display: [f32; 2], colors: &Colors) {
        let layout = layout(self, display);
        let s = |value: f32| value * layout.scale;
        let tint = colors.accent.with_alpha(0x2e);
        let fill = |frame: &mut Frame, area: Area, color: Color, round: f32| {
            frame.fill_rect(area.min, area.max, color, s(round));
        };
        fill(frame, layout.whole, colors.back, 12.);
        for (at, (page, area)) in self.pages.iter().zip(&layout.tabs).enumerate() {
            let is_shown = at == self.page;
            if is_shown {
                fill(frame, *area, tint, ROUND);
            }
            let color = if is_shown {
                colors.accent
            } else {
                colors.muted
            };
            frame.text_with(
                area.middle(),
                page.name,
                color,
                s(TEXT),
                p::CENTERED | p::PLAIN,
            );
        }
        let Some(page) = self.pages.get(self.page) else {
            return;
        };
        for (at, area) in &layout.rows {
            let is_focused = self.focus == Some(Focus::Row(*at));
            self.draw_row(
                frame,
                &page.rows[*at],
                *area,
                is_focused,
                layout.scale,
                colors,
            );
        }
        for ((at, button), area) in page.buttons.iter().enumerate().zip(&layout.buttons) {
            let is_focused = self.focus == Some(Focus::Button(at));
            let (back, ink) = match (is_focused, at) {
                (true, _) => (colors.accent, colors.on_accent),
                (false, 0) => (tint, colors.accent),
                (false, _) => (colors.raised, colors.ink),
            };
            fill(frame, *area, back, ROUND);
            let label = cut(&button.label, s(TEXT), area.max[0] - area.min[0] - s(12.));
            frame.text_with(area.middle(), &label, ink, s(TEXT), p::CENTERED | p::PLAIN);
        }
        // More rows than fit: a line at the end they go on.
        for (is_more, row) in [
            (layout.more[0], layout.rows.first()),
            (layout.more[1], layout.rows.last()),
        ] {
            if let (true, Some((at, area))) = (is_more, row) {
                let is_top = layout.rows.first().is_some_and(|first| first.0 == *at);
                let y = if is_top && layout.more[0] {
                    area.min[1] - s(6.)
                } else {
                    area.max[1] + s(4.)
                };
                let x = area.middle()[0];
                let line = Area::new(x - s(24.), y, s(48.), s(3.));
                fill(frame, line, colors.off, 2.);
            }
        }
        if let Some(at) = self.pointer {
            frame.fill_circle(at, s(7.), Color::BLACK.with_alpha(0xb0));
            frame.fill_circle(at, s(5.), Color::WHITE);
        }
    }

    fn draw_row(
        &self,
        frame: &mut Frame,
        row: &Row<A>,
        area: Area,
        is_focused: bool,
        scale: f32,
        colors: &Colors,
    ) {
        let s = |value: f32| value * scale;
        let (left, right) = (area.min[0] + s(14.), area.max[0] - s(14.));
        if is_focused {
            frame.fill_rect(area.min, area.max, colors.raised, s(ROUND));
            let edge = [area.min[0] + s(4.), area.max[1] - s(10.)];
            frame.fill_rect(
                [area.min[0], area.min[1] + s(10.)],
                edge,
                colors.accent,
                s(2.),
            );
        }
        let plain = p::PLAIN;
        match row {
            Row::Title(title) => {
                let y = area.max[1] - s(SMALL + 7.);
                let title = cut(title, s(SMALL), right - left);
                frame.text_with([left, y], &title, colors.muted, s(SMALL), plain);
            }
            Row::Switch { label, is_on, .. } => {
                let label = cut(label, s(TEXT), right - left - s(60.));
                frame.text_with(
                    [left, area.line(s(TEXT))],
                    &label,
                    colors.ink,
                    s(TEXT),
                    plain,
                );
                let (width, height) = (s(40.), s(22.));
                let y = area.middle()[1] - height / 2.;
                let knob = Area::new(right - width, y, width, height);
                let color = if *is_on { colors.accent } else { colors.off };
                frame.fill_rect(knob.min, knob.max, color, height / 2.);
                let x = if *is_on {
                    knob.max[0] - height / 2.
                } else {
                    knob.min[0] + height / 2.
                };
                let dot = if *is_on {
                    colors.on_accent
                } else {
                    colors.muted
                };
                frame.fill_circle([x, knob.middle()[1]], s(8.), dot);
            }
            Row::Item {
                label,
                value,
                is_current,
                ..
            } => {
                // A long value leaves the label its half.
                let room = right - left - s(16.);
                let for_value = (room - width_of(label, s(TEXT))).max(room / 2.);
                let value = cut(value, s(TEXT), for_value);
                let label = cut(label, s(TEXT), room - width_of(&value, s(TEXT)));
                let color = if *is_current {
                    colors.accent
                } else {
                    colors.ink
                };
                let y = area.line(s(TEXT));
                frame.text_with([left, y], &label, color, s(TEXT), plain);
                if !value.is_empty() {
                    let color = if *is_current {
                        colors.accent
                    } else {
                        colors.muted
                    };
                    frame.text_with([right, y], &value, color, s(TEXT), p::RIGHT | plain);
                }
            }
        }
    }
}

/// Some text at the top in the middle. `lit` goes from 1 to 0 while it lights
/// up.
pub fn message(
    frame: &mut Frame,
    display: [f32; 2],
    text: &str,
    is_error: bool,
    colors: &Colors,
    lit: f32,
) {
    let scale = (display[1] / 1080.).max(0.66);
    let s = |value: f32| value * scale;
    let size = s(TEXT);
    let text = cut(text, size, (display[0] - s(120.)).min(s(900.)));
    let width = width_of(&text, size) + s(36.);
    let area = Area::new((display[0] - width) / 2., s(48.), width, s(44.));
    let light = if is_error {
        colors.error
    } else {
        colors.accent
    };
    frame.fill_rect(
        area.min,
        area.max,
        mix(colors.back, light, 0.55 * lit),
        s(ROUND),
    );
    let ink = if is_error { colors.error } else { colors.ink };
    frame.text_with(area.middle(), &text, ink, size, p::CENTERED | p::PLAIN);
}

fn mix(from: Color, to: Color, part: f32) -> Color {
    let (from, to) = (from.to_rgba(), to.to_rgba());
    let [r, g, b] = [0, 1, 2].map(|at| {
        let (from, to) = (f32::from(from[at]), f32::from(to[at]));
        (from + (to - from) * part).round() as u8
    });
    Color::rgba(r, g, b, from[3])
}

/// The small line in the corner that stays while the panel is closed: where
/// the run is, its hits there and in all.
pub fn line(
    frame: &mut Frame,
    display: [f32; 2],
    split: &str,
    here: u32,
    all: u32,
    colors: &Colors,
) {
    let scale = (display[1] / 1080.).max(0.66);
    let s = |value: f32| value * scale;
    let size = s(TEXT);
    let (here, all) = (here.to_string(), format!("Total {all}"));
    let split = cut(split, size, s(420.));
    let gap = s(18.);
    let widths = [&split, &here, &all].map(|text| width_of(text, size));
    let width = widths.iter().sum::<f32>() + 2. * gap + s(36.);
    let right = display[0] - s(LEFT);
    let area = Area::new(right - width, s(40.), width, s(44.));
    frame.fill_rect(area.min, area.max, colors.back, s(ROUND));
    let y = area.line(size);
    let mut x = area.max[0] - s(18.);
    let ink = |has_hits: bool| if has_hits { colors.accent } else { colors.ink };
    for (text, width, color) in [
        (&all, widths[2], colors.muted),
        (&here, widths[1], ink(here != "0")),
        (&split, widths[0], colors.ink),
    ] {
        frame.text_with([x, y], text, color, size, p::RIGHT | p::PLAIN);
        x -= width + gap;
    }
}

/// Draw last, including while the interactive panel is open.
pub fn status(frame: &mut Frame, display: [f32; 2], entries: &[String], colors: &Colors) {
    let Some((code, rows)) = entries.split_last() else {
        return;
    };
    let size = (display[1] / 60.).clamp(16., 32.);
    let pad = size * 0.65;
    let step = size * 1.35;
    let per_column = ((display[1] - pad * 4.) / step - 1.).max(1.) as usize;
    let width = rows
        .iter()
        .map(|text| width_of(text, size))
        .fold(0., f32::max)
        + pad * 2.;
    let columns = rows.len().div_ceil(per_column).max(1);
    let width = width.min((display[0] - pad * 2.) / columns as f32);
    let total = (width * columns as f32)
        .max(width_of(code, size) + pad * 2.)
        .min(display[0] - pad * 2.);
    let height = step * (rows.len().min(per_column) + 1) as f32 + 2. * pad;
    let x = display[0] - total - pad;
    let y = display[1] - height - pad;
    frame.fill_rect([x, y], [x + total, y + height], colors.back, ROUND);
    for (i, text) in rows.iter().enumerate() {
        let at = [
            x + pad + (i / per_column) as f32 * width,
            y + pad + (i % per_column) as f32 * step,
        ];
        frame.text_with(
            at,
            &cut(text, size, width - 2. * pad),
            colors.ink,
            size,
            p::PLAIN,
        );
    }
    frame.text_with(
        [x + pad, y + height - pad - step],
        code,
        colors.accent,
        size,
        p::PLAIN,
    );
}
