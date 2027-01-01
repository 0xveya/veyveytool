//! Where everything in the windows is, and how it's drawn.
use crate::arrange::{Area, GAP, MARGIN, Place, unit};
use crate::{Focus, Kind, Page, Panel, Piece, Row, arrange::Along, motion::Look, rainbow::Rainbow};
use std::ops::Range;
use veyveytool_overlay::{Color, Frame, protocol as p};
use veyveytool_theme::{Color as Rgb, Palette};

/// Sizes in a game that is 1080 pixels high.
/// A window is narrower where they wouldn't fit beside each other.
const WIDTHS: [f32; 2] = [210., 300.];
const BESIDE: f32 = 10.;
const TOP: f32 = 40.;
const LEFT: f32 = 24.;
const BAR: f32 = 38.;
const PADDING: f32 = 8.;
const ROW: f32 = 32.;
const TITLE: f32 = 30.;
const SEARCH: f32 = 32.;
const BUTTON: f32 = 34.;
const BETWEEN: f32 = 6.;
/// The most that is shown of a long list.
const LIST: f32 = 640.;
const TEXT: f32 = 17.;
const SMALL: f32 = 14.;
const ROUND: f32 = 6.;
const MESSAGE: f32 = 20.;

/// What everything is drawn in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors {
    pub(crate) back: Color,
    /// Behind what has the focus, and other buttons than the first.
    raised: Color,
    /// A switch that's off.
    off: Color,
    pub(crate) ink: Color,
    pub(crate) muted: Color,
    pub(crate) accent: Color,
    /// Behind the first button.
    soft: Color,
    on_accent: Color,
    error: Color,
    /// Around everything.
    pub(crate) rainbow: Option<Rainbow>,
}

impl From<&Palette> for Colors {
    fn from(palette: &Palette) -> Self {
        /// Between a text and what's behind it. A theme can't hide what is on.
        const READABLE: f32 = 4.5;
        let color = |Rgb(color): Rgb| {
            let [_, r, g, b] = color.to_be_bytes();
            Color::rgb(r, g, b)
        };
        let ink = |text: Rgb| color(text.readable_on(palette.background, READABLE));
        Self {
            // The game can be seen through it a little.
            back: color(palette.background).with_alpha(0xf0),
            raised: color(palette.popup),
            off: color(palette.surface.mix(palette.text, 0.2)),
            ink: ink(palette.text),
            muted: ink(palette.muted),
            accent: ink(palette.accent),
            soft: ink(palette.accent).with_alpha(0x2e),
            on_accent: color(palette.on_accent),
            error: ink(palette.bad),
            rainbow: None,
        }
    }
}

impl Colors {
    /// With only this part of what they cover.
    fn faded(&self, part: f32) -> Self {
        if part >= 1. {
            return *self;
        }
        let fade = |color: Color| {
            let alpha = f32::from(color.to_rgba()[3]) * part.max(0.);
            color.with_alpha(alpha.round() as u8)
        };
        Self {
            back: fade(self.back),
            raised: fade(self.raised),
            off: fade(self.off),
            ink: fade(self.ink),
            muted: fade(self.muted),
            accent: fade(self.accent),
            soft: fade(self.soft),
            on_accent: fade(self.on_accent),
            error: fade(self.error),
            rainbow: self.rainbow.map(|rainbow| Rainbow {
                part: rainbow.part * part.max(0.),
                ..rainbow
            }),
        }
    }
}

/// One window with everything in it that's in sight.
pub(crate) struct Window {
    pub page: usize,
    scale: f32,
    pub whole: Area,
    pub bar: Area,
    pub search: Option<Area>,
    /// Each with its place in the page.
    pub rows: Vec<(usize, Area)>,
    pub buttons: Vec<Area>,
    /// Whether there are rows above and below the ones in sight.
    more: [bool; 2],
}

impl Window {
    pub fn at(&self, at: [f32; 2]) -> Option<Focus> {
        let row = self.rows.iter().find(|(_, area)| area.has(at));
        let button = self.buttons.iter().position(|area| area.has(at));
        let is_search = self.search.is_some_and(|area| area.has(at));
        (self.bar.has(at).then_some(Focus::Title))
            .or_else(|| is_search.then_some(Focus::Search))
            .or_else(|| row.map(|(row, _)| Focus::Row(*row)))
            .or_else(|| button.map(Focus::Button))
    }

    /// What empties the search.
    pub fn clear(&self) -> Option<Area> {
        let area = self.search?;
        let size = area.size()[1];
        Some(Area::new(area.max[0] - size, area.min[1], size, size))
    }

    /// The same on its way.
    fn looking(mut self, look: &Look) -> Self {
        let rows = self.rows.iter_mut().map(|(_, area)| area);
        for area in rows
            .chain(&mut self.buttons)
            .chain(&mut self.search)
            .chain([&mut self.whole, &mut self.bar])
        {
            *area = look.area(*area);
        }
        self.scale *= look.scale;
        self
    }
}

/// About how wide text gets. Only the game's side can measure it, and it's
/// close enough to leave room.
pub(crate) fn width_of(text: &str, size: f32) -> f32 {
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
pub(crate) fn cut(text: &str, size: f32, room: f32) -> String {
    if width_of(text, size) <= room {
        return text.to_owned();
    }
    let mut cut: String = text.to_owned();
    while !cut.is_empty() && width_of(&cut, size) + size * 0.8 > room {
        cut.pop();
    }
    format!("{}…", cut.trim_end())
}

/// The end of a text that fits.
fn cut_start(text: &str, size: f32, room: f32) -> String {
    let mut cut = text;
    while width_of(cut, size) > room {
        let mut rest = cut.chars();
        rest.next();
        cut = rest.as_str();
    }
    cut.to_owned()
}

fn height_of<A>(row: &Row<A>) -> f32 {
    match row {
        Row::Title(_) => TITLE,
        _ => ROW,
    }
}

/// The rows in sight from this one on, or from an earlier one if there would
/// be room left below, and how high they are.
fn rows_in<A>(page: &Page<A>, from: usize, room: f32) -> (Range<usize>, f32) {
    let heights: Vec<f32> = page.rows.iter().map(height_of).collect();
    let mut last = heights.len();
    let mut left = room;
    while last > 0 && heights[last - 1] <= left {
        last -= 1;
        left -= heights[last];
    }
    let from = from.min(last);
    let mut used = 0.;
    let mut to = from;
    while to < heights.len() && used + heights[to] <= room {
        used += heights[to];
        to += 1;
    }
    (from..to, used)
}

/// The buttons in lines, as many in each as have room.
fn lines_of<A>(page: &Page<A>, inside: f32) -> Vec<Vec<f32>> {
    let mut lines: Vec<Vec<f32>> = Vec::new();
    let mut left = 0.;
    for button in &page.buttons {
        let width = (width_of(&button.label, TEXT) + 20.).min(inside);
        match lines.last_mut() {
            Some(line) if width <= left => line.push(width),
            _ => {
                lines.push(vec![width]);
                left = inside;
            }
        }
        left -= width + BETWEEN;
    }
    lines
}

fn width(count: usize, display: [f32; 2]) -> f32 {
    let count = count.max(1) as f32;
    let room = display[0] / unit(display) - 2. * LEFT + BESIDE;
    (room / count - BESIDE).floor().clamp(WIDTHS[0], WIDTHS[1])
}

/// Where a window is until someone moves it: in a row from the left.
fn default_place(at: usize, count: usize, display: [f32; 2]) -> Place {
    let width = width(count, display);
    let room = display[0] / unit(display) - 2. * LEFT - width;
    let step = (room / count.saturating_sub(1).max(1) as f32).clamp(0., width + BESIDE);
    let x = (LEFT + step * at as f32).round();
    Place::new(Along::start(x), Along::start(TOP))
}

impl<A> Panel<A> {
    pub(crate) fn place_of(&self, page: usize) -> Place {
        let known = (self.pages.get(page))
            .and_then(|page| self.arrangement.windows.get(page.name))
            .copied();
        known.unwrap_or_else(|| default_place(page, self.pages.len(), self.display))
    }

    pub(crate) fn window(&self, at: usize) -> Option<Window> {
        let page = self.pages.get(at)?;
        let place = self.place_of(at);
        let scale = unit(self.display) * place.scale();
        let s = |value: f32| value * scale;
        let width = width(self.pages.len(), self.display);
        let inside = width - 2. * PADDING;
        let is_folded = place.is_folded;
        let lines = lines_of(page, inside);
        let below = match lines.len() {
            0 => 0.,
            count => PADDING + count as f32 * (BUTTON + BETWEEN) - BETWEEN,
        };
        let above = match page.search {
            Some(_) => BAR + SEARCH + BETWEEN,
            None => BAR,
        };
        let fixed = above + PADDING + below;
        let room = (self.display[1] / scale - 2. * MARGIN - fixed).clamp(ROW, LIST);
        let from = self.from.get(page.name).copied().unwrap_or(0);
        let (shown, used) = rows_in(page, from, room);
        let height = if is_folded { BAR } else { fixed + used };
        let size = [s(width), s(height)];
        let [left, top] = place.at(size, self.display);
        let mut window = Window {
            page: at,
            scale,
            whole: Area::new(left, top, size[0], size[1]).sharp(),
            bar: Area::new(left, top, s(width), s(BAR)).sharp(),
            search: None,
            rows: Vec::new(),
            buttons: Vec::new(),
            more: [false; 2],
        };
        if is_folded {
            return Some(window);
        }
        window.more = [shown.start > 0, shown.end < page.rows.len()];
        window.search = page
            .search
            .as_ref()
            .map(|_| Area::new(left + s(PADDING), top + s(BAR), s(inside), s(SEARCH)).sharp());
        let mut y = above;
        for row in shown {
            let height = height_of(&page.rows[row]);
            let area = Area::new(left + s(PADDING), top + s(y), s(inside), s(height));
            window.rows.push((row, area.sharp()));
            y += height;
        }
        y += PADDING;
        for line in lines {
            // What the texts leave free is shared evenly.
            let count = line.len() as f32;
            let free = (inside - BETWEEN * (count - 1.) - line.iter().sum::<f32>()) / count;
            let mut x = PADDING;
            for width in line {
                let width = width + free;
                let area = Area::new(left + s(x), top + s(y), s(width), s(BUTTON));
                window.buttons.push(area.sharp());
                x += width + BETWEEN;
            }
            y += BUTTON + BETWEEN;
        }
        Some(window)
    }

    /// The button that ends arranging.
    pub(crate) fn done(&self) -> Area {
        let s = |value: f32| value * unit(self.display);
        let width = s(120.);
        let y = self.display[1] - s(MARGIN + BAR);
        Area::new((self.display[0] - width) / 2., y, width, s(BAR)).sharp()
    }

    /// Draws the pieces, and as much of the windows as is `shown`: 0 when they
    /// are closed, 1 when they are all there.
    pub fn draw(&self, frame: &mut Frame, colors: &Colors, shown: f32) {
        let is_open = shown > 0.;
        let colors = &Colors {
            rainbow: self.motion.rainbow.then_some(Rainbow {
                seconds: self.seconds,
                span: 950. * unit(self.display),
                part: 1.,
            }),
            ..*colors
        };
        let (kept, mut others): (Vec<_>, Vec<_>) = self.hud.iter().partition(|piece| piece.is_kept);
        let is_arranging = is_open && self.arranging.is_some();
        if is_arranging {
            frame.fill_rect([0.; 2], self.display, Color::BLACK.with_alpha(0x70), 0.);
        }
        let draw_pieces = |frame: &mut Frame, pieces: Vec<&Piece>| {
            let shown = (pieces.into_iter()).filter(|piece| is_arranging || !piece.is_empty());
            shown.for_each(|piece| piece.draw(frame, &self.arrangement, self.display, colors));
        };
        // Windows cover the pieces, unless those are what is moved.
        if !is_arranging {
            draw_pieces(frame, others);
            others = Vec::new();
        }
        if is_open {
            if self.motion.dims && !is_arranging {
                let dark = Color::BLACK.with_alpha((f32::from(0x80_u8) * shown) as u8);
                frame.fill_rect([0.; 2], self.display, dark, 0.);
            }
            let windows = self.windows();
            let count = windows.len();
            let mut from_left: Vec<_> = (windows.iter())
                .map(|window| (window.page, window.whole.min[0]))
                .collect();
            from_left.sort_by(|(_, a), (_, b)| a.total_cmp(b));
            for window in windows {
                let at = from_left.iter().position(|(page, _)| *page == window.page);
                let (at, whole) = (at.unwrap_or(0), window.whole);
                let look = (self.motion).look(shown, at, count, whole, self.display);
                self.draw_window(frame, window, &look, is_arranging, colors);
            }
        }
        draw_pieces(frame, others);
        draw_pieces(frame, kept);
        if !is_open {
            return;
        }
        let s = |value: f32| value * unit(self.display);
        if let Some(item) = self.arranging {
            if let Some(area) = self.handle(item) {
                let off = s(3.);
                let (min, max) = (area.min.map(|v| v - off), area.max.map(|v| v + off));
                frame.rect(min, max, colors.accent, s(2.), s(ROUND));
            }
            let done = self.done();
            frame.fill_rect(done.min, done.max, colors.accent, s(ROUND));
            let (at, flags) = (done.middle(), p::CENTERED | p::PLAIN);
            frame.text_with(at, "Done", colors.on_accent, s(TEXT), flags);
        }
        if let Some(at) = self.pointer.filter(|_| !self.has_own_pointer) {
            draw_arrow(frame, at.map(f32::round), unit(self.display));
        }
    }

    fn draw_window(
        &self,
        frame: &mut Frame,
        window: Window,
        look: &Look,
        is_bar: bool,
        colors: &Colors,
    ) {
        let Some(page) = self.pages.get(window.page) else {
            return;
        };
        let window = window.looking(look);
        let colors = &colors.faded(look.alpha);
        let s = |value: f32| value * window.scale;
        let has_focus = !is_bar && self.page == window.page;
        let focus = self.focus.filter(|_| has_focus);
        let mut whole = if is_bar { window.bar } else { window.whole };
        let end = whole.max[1];
        let bottom = window.bar.max[1] + (end - window.bar.max[1]) * look.unfolded;
        whole.max[1] = bottom;
        // Nothing sticks out while it unfolds.
        let seen = |area: &Area| {
            let whole = (end - area.max[1]).min(area.size()[1]).max(1.);
            colors.faded(((bottom - area.max[1]) / whole).clamp(0., 1.))
        };
        frame.fill_rect(whole.min, whole.max, colors.back, s(ROUND));
        if focus == Some(Focus::Title) {
            frame.fill_rect(window.bar.min, window.bar.max, colors.raised, s(ROUND));
        }
        if let Some(rainbow) = colors.rainbow {
            rainbow.around(frame, &whole, s(ROUND), s(2.));
        }
        let ink = if has_focus { colors.accent } else { colors.ink };
        let at = [
            window.bar.min[0] + s(PADDING + 8.),
            window.bar.line(s(TEXT)),
        ];
        frame.text_with(at, page.name, ink, s(TEXT), p::PLAIN);
        if is_bar {
            return;
        }
        if let (Some(area), Some(text)) = (window.search, &page.search) {
            let is_focused = focus == Some(Focus::Search);
            // Once a second.
            let has_caret = is_focused && self.seconds.fract() < 0.6;
            let colors = &seen(&area);
            draw_search(frame, &window, area, text, [is_focused, has_caret], colors);
        }
        // The mouse doesn't end a search, and still shows what it would choose.
        let pointed = (self.pointer)
            .filter(|_| !is_bar && self.is_typing() && look.unfolded >= 1.)
            .and_then(|at| window.at(at))
            .filter(|focus| page.has(*focus));
        for (at, area) in &window.rows {
            let row = Some(Focus::Row(*at));
            let is_focused = focus == row || pointed == row;
            draw_row(
                frame,
                &page.rows[*at],
                *area,
                is_focused,
                window.scale,
                &seen(area),
            );
        }
        let buttons = page.buttons.iter().zip(&window.buttons);
        for (at, (button, area)) in buttons.enumerate() {
            let button_ = Some(Focus::Button(at));
            let is_focused = focus == button_ || pointed == button_;
            let colors = &seen(area);
            let (back, ink) = match (is_focused, at) {
                (true, _) => (colors.accent, colors.on_accent),
                (false, 0) => (colors.soft, colors.accent),
                (false, _) => (colors.raised, colors.ink),
            };
            frame.fill_rect(area.min, area.max, back, s(ROUND));
            if let Some(rainbow) = colors.rainbow {
                rainbow.around(frame, area, s(ROUND), s(1.));
            }
            let label = cut(&button.label, s(TEXT), area.size()[0] - s(8.));
            let flags = p::CENTERED | p::PLAIN;
            frame.text_with(area.middle(), &label, ink, s(TEXT), flags);
        }
        // More rows than fit: a line at the end they go on.
        let ends = [window.rows.first(), window.rows.last()];
        for (at, row) in ends.into_iter().enumerate() {
            if let (true, Some((_, area))) = (window.more[at], row) {
                let y = if at == 0 {
                    area.min[1] - s(3.)
                } else {
                    area.max[1] + s(2.)
                };
                let x = area.middle()[0];
                let (min, max) = ([x - s(20.), y], [x + s(20.), y + s(3.)]);
                frame.fill_rect(min, max, seen(area).off, s(1.5));
            }
        }
    }

    /// What can be grabbed to move something.
    pub(crate) fn handle(&self, (kind, at): (Kind, usize)) -> Option<Area> {
        match kind {
            Kind::Piece => {
                let piece = self.hud.get(at)?;
                Some(piece.layout(&self.arrangement, self.display).whole)
            }
            Kind::Window => Some(self.window(at)?.bar),
        }
    }
}

/// What a window is searched for. `states` are whether it has the focus, and
/// whether the place to type is marked.
fn draw_search(
    frame: &mut Frame,
    window: &Window,
    area: Area,
    text: &str,
    [is_focused, has_caret]: [bool; 2],
    colors: &Colors,
) {
    let s = |value: f32| value * window.scale;
    frame.fill_rect(area.min, area.max, colors.raised, s(ROUND));
    match colors.rainbow {
        Some(rainbow) => rainbow.around(frame, &area, s(ROUND), s(1.)),
        None if is_focused => {
            frame.rect(area.min, area.max, colors.accent, s(1.), s(ROUND));
        }
        None => {}
    }
    let y = area.middle()[1];
    let glass = [area.min[0] + s(14.), y - s(1.5)];
    frame.circle(glass, s(4.5), colors.muted, s(1.5));
    let handle = [3.3, 7.3].map(|by| [glass[0] + s(by), glass[1] + s(by)]);
    frame.line(handle[0], handle[1], colors.muted, s(1.5));
    let left = area.min[0] + s(28.);
    let at = [left, area.line(s(TEXT))];
    let room = area.max[0] - left - s(SEARCH);
    if text.is_empty() && !is_focused {
        frame.text_with(at, "Search", colors.muted, s(TEXT), p::PLAIN);
        return;
    }
    let shown = cut_start(text, s(TEXT), room);
    let caret = if has_caret { "|" } else { "" };
    frame.text_with(
        at,
        &format!("{shown}{caret}"),
        colors.ink,
        s(TEXT),
        p::PLAIN,
    );
    if let Some(clear) = window.clear().filter(|_| !text.is_empty()) {
        let ([x, y], by) = (clear.middle(), s(4.));
        frame.line([x - by, y - by], [x + by, y + by], colors.muted, s(1.5));
        frame.line([x - by, y + by], [x + by, y - by], colors.muted, s(1.5));
    }
}

fn draw_row<A>(
    frame: &mut Frame,
    row: &Row<A>,
    area: Area,
    is_focused: bool,
    scale: f32,
    colors: &Colors,
) {
    let s = |value: f32| value * scale;
    let (left, right) = (area.min[0] + s(8.), area.max[0] - s(8.));
    let plain = p::PLAIN;
    if is_focused {
        frame.fill_rect(area.min, area.max, colors.raised, s(ROUND));
        if let Some(rainbow) = colors.rainbow {
            rainbow.around(frame, &area, s(ROUND), s(1.));
        }
    }
    let y = area.line(s(TEXT));
    match row {
        Row::Title(title) => {
            let y = area.max[1] - s(SMALL + 5.);
            let title = cut(title, s(SMALL), right - left);
            frame.text_with([left, y], &title, colors.muted, s(SMALL), plain);
        }
        Row::Switch { label, is_on, .. } => {
            let label = cut(label, s(TEXT), right - left - s(42.));
            frame.text_with([left, y], &label, colors.ink, s(TEXT), plain);
            let (width, height) = (s(32.), s(18.));
            let y = area.middle()[1] - height / 2.;
            let knob = Area::new(right - width, y, width, height).sharp();
            let (back, dot, x) = if *is_on {
                (colors.accent, colors.on_accent, knob.max[0] - height / 2.)
            } else {
                (colors.off, colors.muted, knob.min[0] + height / 2.)
            };
            frame.fill_rect(knob.min, knob.max, back, height / 2.);
            frame.fill_circle([x, knob.middle()[1]], s(6.5), dot);
        }
        Row::Item {
            label,
            value,
            is_current,
            ..
        } => {
            // A long value leaves the label its half.
            let room = right - left - s(12.);
            let for_value = (room - width_of(label, s(TEXT))).max(room / 2.);
            let value = cut(value, s(TEXT), for_value);
            let label = cut(label, s(TEXT), room - width_of(&value, s(TEXT)));
            let (ink, muted) = if *is_current {
                (colors.accent, colors.accent)
            } else {
                (colors.ink, colors.muted)
            };
            frame.text_with([left, y], &label, ink, s(TEXT), plain);
            if !value.is_empty() {
                frame.text_with([right, y], &value, muted, s(TEXT), p::RIGHT | plain);
            }
        }
    }
}

/// A pointer with its tip there, for when the desktop doesn't show its own.
fn draw_arrow(frame: &mut Frame, tip: [f32; 2], unit: f32) {
    const SHAPE: [[f32; 2]; 7] = [
        [0., 0.],
        [0., 17.],
        [3.9, 15.4],
        [6.4, 20.6],
        [9.2, 19.4],
        [6.9, 14.1],
        [12., 12.],
    ];
    let shape = SHAPE.map(|at| [0, 1].map(|axis| tip[axis] + at[axis] * unit));
    let [top, left, notch, end, side, inner, right] = shape;
    frame.polyline(&shape, Color::BLACK, 2.5 * unit, true);
    frame.fill_convex(&[top, left, right], Color::WHITE);
    // A bit into the other one, so that nothing shows between them.
    let up = |[x, y]: [f32; 2]| [x, y - unit];
    frame.fill_convex(&[up(notch), end, side, up(inner)], Color::WHITE);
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
    let s = |value: f32| value * unit(display);
    let size = s(MESSAGE);
    let text = cut(text, size, (display[0] - s(120.)).min(s(900.)));
    let width = width_of(&text, size) + s(36.);
    let area = Area::new((display[0] - width) / 2., s(48.), width, s(44.));
    let light = if is_error {
        colors.error
    } else {
        colors.accent
    };
    let back = mix(colors.back, light, 0.55 * lit);
    frame.fill_rect(area.min, area.max, back, s(GAP));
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
