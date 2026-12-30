//! The window on X11.
mod xcb;

use super::cursor;
use super::{Events, Screen, keystroke};
use crate::{Event, Modifiers, Options, WHEEL_STEP};
use anyhow::Result;
use std::os::fd::RawFd;
use std::time::{Duration, Instant};
use veyveytool_pane_canvas::{Canvas, Rect};
use xcb::{Bytes, Connection, Root};

// Names that every server has the same number for.
const ATOM: u32 = 4;
const CARDINAL: u32 = 6;
const RESOURCE_MANAGER: u32 = 23;
const STRING: u32 = 31;
const WM_NAME: u32 = 39;
const WM_NORMAL_HINTS: u32 = 40;
const WM_SIZE_HINTS: u32 = 41;
const WM_CLASS: u32 = 67;

/// A way to scroll that a mouse or touchpad has.
struct Wheel {
    device: u16,
    /// Which of its numbers says how far it is.
    number: u16,
    is_vertical: bool,
    /// How much that number changes with a step.
    step: f64,
    last: Option<f64>,
}

pub(super) struct X11 {
    connection: Connection,
    root: Root,
    window: u32,
    /// What pixels are drawn with.
    context: u32,
    size: (usize, usize),
    scale: f32,
    origin: (i32, i32),
    is_bgr: bool,
    input: u8,
    delete: u32,
    protocols: u32,
    /// The first symbol of every key from 8 on.
    keys: Vec<u32>,
    wheels: Vec<Wheel>,
    hand: u32,
    has_pointer: bool,
    has_keyboard: bool,
    is_mapped: bool,
    is_covered: bool,
    /// Whether the server lost what the window showed.
    is_lost: bool,
    /// Between two pictures of the display.
    interval: Duration,
    next_frame: Instant,
    waits_for_frame: bool,
}

impl X11 {
    pub fn open(options: &Options) -> Result<Self> {
        let (connection, root) = Connection::open()?;
        let resources = property(&connection, root.window, RESOURCE_MANAGER);
        let scale = scale(&connection, &root, &resources);
        let (width, height) = options.size;
        let size = ((width * scale) as usize, (height * scale) as usize);
        let window = connection.new_id();
        let context = connection.new_id();
        let mut this = Self {
            size,
            scale,
            origin: (0, 0),
            is_bgr: resource(&resources, "Xft.rgba") == Some("bgr"),
            window,
            context,
            input: connection.extension(c"XInputExtension").unwrap_or_default(),
            delete: connection.atom("WM_DELETE_WINDOW"),
            protocols: connection.atom("WM_PROTOCOLS"),
            keys: Vec::new(),
            wheels: Vec::new(),
            hand: 0,
            has_pointer: false,
            has_keyboard: false,
            is_mapped: false,
            is_covered: false,
            is_lost: true,
            interval: interval(&connection, root.window),
            next_frame: Instant::now(),
            waits_for_frame: false,
            connection,
            root,
        };
        this.create_window(options);
        this.select_input();
        this.hand = this.load_hand(&resources);
        // MapWindow
        this.connection.send(Bytes::request(8, 0).word(window));
        Ok(this)
    }

    fn create_window(&self, options: &Options) {
        /// Keys, being uncovered, moved, mapped and focused.
        const EVENTS: u32 = 1 | 1 << 1 | 1 << 15 | 1 << 16 | 1 << 17 | 1 << 21;
        let (window, root) = (self.window, self.root.window);
        let size = (self.size.0 as u16, self.size.1 as u16);
        let (depth, visual) = (self.root.visual.map_or(0, |_| 24), self.root.visual);
        // CreateWindow, in a corner until the window manager knows better.
        let request = Bytes::request(1, depth).words(&[window, root, 0]);
        let request = request.short(size.0).short(size.1).short(0).short(1);
        let request = request.word(visual.unwrap_or_default());
        self.connection.send(match visual {
            // Colours of its own need a map, and a border that isn't the root's.
            Some(visual) => {
                let map = self.connection.new_id();
                let create = Bytes::request(78, 0).words(&[map, root, visual]);
                self.connection.send(create);
                request.words(&[1 << 3 | 1 << 11 | 1 << 13, 0, EVENTS, map])
            }
            None => request.words(&[1 << 11, EVENTS]),
        });
        // CreateGC
        let request = Bytes::request(55, 0).words(&[self.context, window, 0]);
        self.connection.send(request);

        let utf8 = self.connection.atom("UTF8_STRING");
        let name = self.connection.atom("_NET_WM_NAME");
        let process = self.connection.atom("_NET_WM_PID");
        let title = options.title.as_bytes();
        self.set_text(WM_NAME, STRING, title);
        self.set_text(name, utf8, title);
        let app_id = &options.app_id;
        // Once for this window and once for all of the program.
        let class = format!("{app_id}\0{app_id}\0");
        self.set_text(WM_CLASS, STRING, class.as_bytes());
        self.set_words(process, CARDINAL, &[std::process::id()]);
        self.set_words(self.protocols, ATOM, &[self.delete]);
        if let Some((width, height)) = options.least {
            /// That there is a least size.
            const LEAST: u32 = 1 << 4;
            let mut hints = [0; 18];
            hints[0] = LEAST;
            hints[5] = (width * self.scale) as u32;
            hints[6] = (height * self.scale) as u32;
            self.set_words(WM_NORMAL_HINTS, WM_SIZE_HINTS, &hints);
        }
    }

    fn set_text(&self, name: u32, kind: u32, text: &[u8]) {
        let request = Bytes::request(18, 0).words(&[self.window, name, kind]);
        let request = request.words(&[8, text.len() as u32]).text(text);
        self.connection.send(request);
    }

    fn set_words(&self, name: u32, kind: u32, words: &[u32]) {
        let request = Bytes::request(18, 0).words(&[self.window, name, kind]);
        let request = request.words(&[32, words.len() as u32]).words(words);
        self.connection.send(request);
    }

    fn select_input(&mut self) {
        const ALL_DEVICES: u16 = 0;
        const ALL_POINTERS: u16 = 1;
        /// Buttons, moves, coming and going.
        const MOUSE: u32 = 1 << 4 | 1 << 5 | 1 << 6 | 1 << 7 | 1 << 8;
        /// Other devices or other ways to scroll.
        const DEVICES: u32 = 1 << 1 | 1 << 11;
        // XIQueryVersion: 2.1 is the first with exact scrolling.
        let version = Bytes::request(self.input, 47).short(2).short(1);
        if self.input != 0 && self.connection.ask(version).is_some() {
            // XISelectEvents
            let request = Bytes::request(self.input, 46).word(self.window);
            let request = request.short(2).short(0);
            let request = request.short(ALL_DEVICES).short(1).word(DEVICES);
            let request = request.short(ALL_POINTERS).short(1).word(MOUSE);
            self.connection.send(request);
            self.find_wheels();
        }
        // Without this, a held key also looks let go over and over.
        if let Some(keyboard) = self.connection.extension(c"XKEYBOARD") {
            let version = Bytes::request(keyboard, 0).short(1).short(0);
            self.connection.ask(version);
            const CORE_KEYBOARD: u16 = 0x100;
            let request = Bytes::request(keyboard, 21);
            let request = request.short(CORE_KEYBOARD).short(0);
            self.connection.ask(request.words(&[1, 1, 0, 0, 0]));
        }
        self.find_keys();
    }

    fn find_keys(&mut self) {
        // GetKeyboardMapping of the keys 8 to 255
        let request = Bytes::request(101, 0).byte(8).byte(248).short(0);
        let Some(answer) = self.connection.ask(request) else {
            return;
        };
        let each = usize::from(answer.byte_at(1));
        let symbols = |key: usize| (0..each).map(move |index| 32 + 4 * (key * each + index));
        let first = |key| {
            let mut symbols = symbols(key).map(|at| answer.word_at(at));
            symbols.find(|symbol| *symbol != 0).unwrap_or_default()
        };
        self.keys = (0..248).map(first).collect();
    }

    fn find_wheels(&mut self) {
        // XIQueryDevice of all of them
        let request = Bytes::request(self.input, 48).short(0).short(0);
        self.wheels.clear();
        if let Some(answer) = self.connection.ask(request) {
            self.wheels = wheels(&answer);
        }
    }

    /// The hand of the theme, or the one every server has.
    fn load_hand(&self, resources: &str) -> u32 {
        let theme = resource(resources, "Xcursor.theme").unwrap_or("default");
        let size = resource(resources, "Xcursor.size").and_then(|size| size.parse().ok());
        let size = cursor::size().or(size);
        // Like other programs, which know the size but not the scale.
        let size = size.unwrap_or((24. * self.scale).round() as u32);
        let [_, hand] = cursor::load(theme, size);
        let cursor = self.connection.new_id();
        if hand.is_some_and(|hand| self.draw_cursor(cursor, &hand).is_some()) {
            return cursor;
        }
        let font = self.connection.new_id();
        // OpenFont, and CreateGlyphCursor with black on white
        let open = Bytes::request(45, 0).word(font).short(6).short(0);
        self.connection.send(open.text(b"cursor"));
        let create = Bytes::request(94, 0).words(&[cursor, font, font]);
        let create = create.short(60).short(61).words(&[0, 0]);
        self.connection
            .send(create.short(0xffff).words(&[u32::MAX]));
        cursor
    }

    /// Makes a cursor with colours, which needs the extension for blending.
    fn draw_cursor(&self, cursor: u32, picture: &cursor::Picture) -> Option<()> {
        let render = self.connection.extension(c"RENDER")?;
        let version = Bytes::request(render, 0).words(&[0, 11]);
        self.connection.ask(version)?;
        // QueryPictFormats: 28 bytes each, with the place and mask of every part.
        let formats = self.connection.ask(Bytes::request(render, 1))?;
        let count = formats.word_at(8) as usize;
        let argb = (0..count).map(|index| 32 + 28 * index).find(|at| {
            let parts: [u16; 8] = std::array::from_fn(|part| formats.short_at(at + 8 + 2 * part));
            formats.byte_at(at + 5) == 32 && parts == [16, 255, 8, 255, 0, 255, 24, 255]
        })?;
        let [map, context, drawn] = [(); 3].map(|()| self.connection.new_id());
        let (width, height) = (picture.width as u16, picture.height as u16);
        // CreatePixmap, CreateGC, PutImage, CreatePicture, CreateCursor
        let create = Bytes::request(53, 32).words(&[map, self.root.window]);
        self.connection.send(create.short(width).short(height));
        let create = Bytes::request(55, 0).words(&[context, map, 0]);
        self.connection.send(create);
        let put = Bytes::request(72, 2).words(&[map, context]);
        let put = put.short(width).short(height).word(0).word(32 << 8);
        self.connection.send(put.words(&picture.pixels));
        let create = Bytes::request(render, 4).words(&[drawn, map, formats.word_at(argb), 0]);
        self.connection.send(create);
        let [x, y] = picture.hot.map(|at| at as u16);
        let create = Bytes::request(render, 27).words(&[cursor, drawn]);
        self.connection.send(create.short(x).short(y));
        Some(())
    }

    fn handle(&mut self, event: &Bytes, events: &mut Events) {
        // The highest bit says that another program sent it.
        let kind = event.byte_at(0);
        match kind & 0x7f {
            2 | 3 => {
                let key = usize::from(event.byte_at(1)).wrapping_sub(8);
                let symbol = self.keys.get(key).copied().unwrap_or_default();
                let modifiers = modifiers(u32::from(event.short_at(28)));
                if let Some(stroke) = keystroke(symbol, modifiers) {
                    events.push_back(match kind & 0x7f {
                        2 => Event::KeyDown(stroke),
                        _ => Event::KeyUp(stroke),
                    });
                }
            }
            9 | 10 => {
                // Not while the desktop has the keyboard for its own keys, and
                // not where the mouse only passes it on.
                let (detail, mode) = (event.byte_at(1), event.byte_at(8));
                if !matches!(mode, 1 | 2) && detail != 5 {
                    self.has_keyboard = kind & 0x7f == 9;
                }
            }
            12 => {
                self.is_lost = true;
                events.push_back(Event::Changed);
            }
            15 => {
                self.is_covered = event.byte_at(8) == 2;
                events.push_back(Event::Changed);
            }
            18 | 19 => {
                self.is_mapped = kind & 0x7f == 19;
                self.is_lost = true;
                events.push_back(Event::Changed);
            }
            22 => {
                let size = (event.short_at(20), event.short_at(22));
                let size = (usize::from(size.0), usize::from(size.1));
                if size != self.size {
                    self.size = size;
                    self.is_lost = true;
                    events.push_back(Event::Changed);
                }
                // The others count from the frame of the window manager.
                if kind & 0x80 != 0 {
                    let at = |at| i32::from(event.short_at(at).cast_signed());
                    self.origin = (at(16), at(18));
                }
            }
            33 if event.word_at(8) == self.protocols && event.word_at(12) == self.delete => {
                events.push_back(Event::Close);
            }
            34 => self.find_keys(),
            35 if event.byte_at(1) == self.input => self.handle_mouse(event, events),
            _ => {}
        }
    }

    fn handle_mouse(&mut self, event: &Bytes, events: &mut Events) {
        /// The server made it up from another kind of scrolling.
        const EMULATED: u32 = 1 << 16;
        let [x, y] = [44, 48].map(|at| event.fixed_at(at) / self.scale);
        let at = Event::Pointer(Some((x, y)));
        let is_emulated = event.word_at(60) & EMULATED != 0;
        let button = event.word_at(16);
        match event.short_at(8) {
            1 | 11 => self.find_wheels(),
            4 => match button {
                1 => events.extend([at, Event::Press]),
                4 | 6 if !is_emulated => events.extend([at, Event::Scroll(WHEEL_STEP)]),
                5 | 7 if !is_emulated => events.extend([at, Event::Scroll(-WHEEL_STEP)]),
                _ => {}
            },
            5 if button == 1 => events.extend([at, Event::Release]),
            6 => {
                events.push_back(at);
                self.scroll(event, events);
            }
            // Not while the desktop has the mouse for itself.
            7 if event.byte_at(18) == 0 => events.push_back(at),
            8 if event.byte_at(18) == 0 => {
                // It may scroll elsewhere until it comes back.
                self.wheels.iter_mut().for_each(|wheel| wheel.last = None);
                events.push_back(Event::Pointer(None));
            }
            _ => {}
        }
    }

    fn scroll(&mut self, event: &Bytes, events: &mut Events) {
        let (mut down, mut aside) = (0., 0.);
        for wheel in &mut self.wheels {
            if wheel.device != event.short_at(56) {
                continue;
            }
            let Some(now) = value(event, wheel.number) else {
                continue;
            };
            let steps = wheel.last.replace(now).map_or(0., |last| last - now) / wheel.step;
            if wheel.is_vertical {
                down += steps as f32 * WHEEL_STEP;
            } else {
                aside += steps as f32 * WHEEL_STEP;
            }
        }
        let by = if down == 0. { aside } else { down };
        if by != 0. {
            events.push_back(Event::Scroll(by));
        }
    }

    fn put(&self, canvas: &Canvas, area: Rect) {
        /// Pixels in a request. Every server takes 256 KB at once.
        const MOST: usize = 60_000;
        let (left, right) = (area.left as usize, area.right as usize);
        let width = right - left;
        let mut top = area.top as usize;
        while top < area.bottom as usize {
            let height = (MOST / width).clamp(1, area.bottom as usize - top);
            let request = Bytes::request(72, 2).words(&[self.window, self.context]);
            let request = request.short(width as u16).short(height as u16);
            let mut request = request.short(left as u16).short(top as u16).word(24 << 8);
            request.0.reserve(width * height * 4);
            for row in top..top + height {
                let start = row * canvas.width;
                let pixels = &canvas.pixels[start + left..start + right];
                request
                    .0
                    .extend(pixels.iter().flat_map(|pixel| pixel.to_ne_bytes()));
            }
            self.connection.send(request);
            top += height;
        }
    }
}

impl Screen for X11 {
    fn fd(&self) -> RawFd {
        self.connection.fd()
    }

    fn flush(&mut self) -> Result<()> {
        self.connection.flush()
    }

    fn read(&mut self, events: &mut Events) -> Result<()> {
        while let Some(event) = self.connection.next_event() {
            self.handle(&event, events);
        }
        self.connection.flush()
    }

    fn deadline(&self) -> Option<Instant> {
        self.waits_for_frame.then_some(self.next_frame)
    }

    fn tick(&mut self, events: &mut Events) {
        // Answers that were waited for may have brought events with them, which
        // no longer wait on the connection.
        while let Some(event) = self.connection.next_event() {
            self.handle(&event, events);
        }
        self.waits_for_frame = false;
    }

    fn is_ready(&mut self) -> bool {
        if !self.is_mapped || self.is_covered {
            return false;
        }
        let is_ready = Instant::now() >= self.next_frame;
        self.waits_for_frame = !is_ready;
        is_ready
    }

    fn show(&mut self, canvas: &Canvas, changed: &[Rect]) {
        if std::mem::take(&mut self.is_lost) {
            let (width, height) = (canvas.width as f32, canvas.height as f32);
            self.put(canvas, Rect::new(0., 0., width, height));
        } else {
            changed.iter().for_each(|area| self.put(canvas, *area));
        }
        self.next_frame = (self.next_frame + self.interval).max(Instant::now());
    }

    fn point(&mut self, has_pointer: bool) {
        if self.has_pointer != has_pointer {
            self.has_pointer = has_pointer;
            // ChangeWindowAttributes: without one it has the arrow around it.
            let cursor = if has_pointer { self.hand } else { 0 };
            let request = Bytes::request(2, 0).words(&[self.window, 1 << 14, cursor]);
            self.connection.send(request);
        }
    }

    fn activate(&mut self) {
        /// What window managers listen for.
        const MANAGERS: u32 = 1 << 19 | 1 << 20;
        let active = self.connection.atom("_NET_ACTIVE_WINDOW");
        let request = Bytes::request(25, 0).words(&[self.root.window, MANAGERS]);
        // A message with 32 bits a word, from a program.
        let request = request.byte(33).byte(32).short(0);
        let request = request.words(&[self.window, active, 1, 0, 0, 0, 0]);
        self.connection.send(request);
    }

    fn size(&self) -> (usize, usize) {
        self.size
    }

    fn scale(&self) -> f32 {
        self.scale
    }

    fn origin(&self) -> (i32, i32) {
        self.origin
    }

    fn is_bgr(&self) -> bool {
        self.is_bgr
    }

    fn has_keyboard(&self) -> bool {
        self.has_keyboard
    }

    fn name(&self) -> String {
        format!("x11:{:x}", self.window)
    }
}

/// Shift, and whether Control, Alt or Super is held.
fn modifiers(state: u32) -> Modifiers {
    Modifiers {
        shift: state & 1 != 0,
        other: state & (1 << 2 | 1 << 3 | 1 << 6) != 0,
    }
}

/// How to scroll, in the answer about all devices.
fn wheels(answer: &Bytes) -> Vec<Wheel> {
    /// The kind of a part that says how to scroll.
    const SCROLL: u16 = 3;
    let mut wheels = Vec::new();
    let mut at = 32;
    for _ in 0..answer.short_at(8) {
        let device = answer.short_at(at);
        let (parts, name) = (answer.short_at(at + 6), answer.short_at(at + 8));
        at += 12 + usize::from(name).next_multiple_of(4);
        for _ in 0..parts {
            let step = answer.long_fixed_at(at + 16);
            if answer.short_at(at) == SCROLL && step != 0. {
                wheels.push(Wheel {
                    device,
                    number: answer.short_at(at + 6),
                    is_vertical: answer.short_at(at + 8) == 1,
                    step,
                    last: None,
                });
            }
            at += usize::from(answer.short_at(at + 2)) * 4;
        }
    }
    wheels
}

/// One of the numbers of a device, if the event has it.
fn value(event: &Bytes, number: u16) -> Option<f64> {
    let (buttons, words) = (event.short_at(52), event.short_at(54));
    let mask = 84 + 4 * usize::from(buttons);
    let number = usize::from(number);
    let has = |number: usize| event.word_at(mask + number / 32 * 4) >> (number % 32) & 1 != 0;
    if number / 32 >= usize::from(words) || !has(number) {
        return None;
    }
    let before = (0..number).filter(|number| has(*number)).count();
    Some(event.long_fixed_at(mask + 4 * usize::from(words) + 8 * before))
}

fn property(connection: &Connection, window: u32, name: u32) -> String {
    let request = Bytes::request(20, 0).words(&[window, name, 0, 0, 1 << 16]);
    let answer = connection.ask(request).unwrap_or_default();
    let length = answer.word_at(16) as usize;
    let text = answer.0.get(32..32 + length).unwrap_or_default();
    String::from_utf8_lossy(text).into_owned()
}

/// A setting that all programs on this display share.
fn resource<'a>(resources: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = resources.lines();
    lines.find_map(|line| Some(line.strip_prefix(name)?.strip_prefix(':')?.trim()))
}

/// Between two pictures of the display.
fn interval(connection: &Connection, root: u32) -> Duration {
    // RRGetScreenInfo
    let rate = connection.extension(c"RANDR").and_then(|randr| {
        let answer = connection.ask(Bytes::request(randr, 5).word(root))?;
        Some(answer.short_at(26)).filter(|rate| (20..1000).contains(rate))
    });
    Duration::from_secs(1) / u32::from(rate.unwrap_or(60))
}

fn scale(connection: &Connection, root: &Root, resources: &str) -> f32 {
    let is_valid = |scale: &f32| scale.is_normal() && *scale > 0.;
    let set = std::env::var("GPUI_X11_SCALE_FACTOR").ok();
    let set = set.and_then(|scale| scale.parse().ok()).filter(is_valid);
    let dots = resource(resources, "Xft.dpi").and_then(|dots| dots.parse::<f32>().ok());
    let set = set.or(dots.map(|dots| dots / 96.).filter(is_valid));
    set.unwrap_or_else(|| scale_of(monitor(connection, root.window).unwrap_or(root.size)))
}

/// The size of the main display, or else of the first, in pixels and
/// millimetres.
fn monitor(connection: &Connection, root: u32) -> Option<[u16; 4]> {
    let randr = connection.extension(c"RANDR")?;
    let version = connection.ask(Bytes::request(randr, 0).words(&[1, 6]))?;
    if (version.word_at(8), version.word_at(12)) < (1, 5) {
        return None;
    }
    // RRGetMonitors that are on
    let answer = connection.ask(Bytes::request(randr, 42).words(&[root, 1]))?;
    let mut at = 32;
    let mut first = None;
    for _ in 0..answer.word_at(12) {
        let millimetres = [16, 20].map(|part| answer.word_at(at + part) as u16);
        let size = [
            answer.short_at(at + 12),
            answer.short_at(at + 14),
            millimetres[0],
            millimetres[1],
        ];
        if !size.contains(&0) {
            if answer.byte_at(at + 4) != 0 {
                return Some(size);
            }
            first = first.or(Some(size));
        }
        at += 24 + 4 * usize::from(answer.short_at(at + 6));
    }
    first
}

/// In steps of 1/12, and never below 1.
fn scale_of(size: [u16; 4]) -> f32 {
    let [width, height, across, down] = size.map(f64::from);
    if across * down == 0. {
        return 1.;
    }
    let dots = (width * height / (across * down)).sqrt() * 25.4;
    let scale = (dots * 12. / 96.).round() / 12.;
    if (1. ..=20.).contains(&scale) {
        scale as f32
    } else {
        1.
    }
}

#[cfg(test)]
mod tests {
    use super::{Bytes, resource, scale_of, value, wheels};

    #[test]
    fn a_large_display_has_a_scale() {
        // 27 inches with 4K, 24 inches with Full HD, and one that says nothing.
        assert_eq!(scale_of([3840, 2160, 597, 336]), 1.6666666);
        assert_eq!(scale_of([1920, 1080, 531, 299]), 1.);
        assert_eq!(scale_of([1920, 1080, 0, 0]), 1.);
    }

    #[test]
    fn resources_have_a_value_after_a_colon() {
        let resources = "Xft.dpiless: 3\nXft.dpi:\t144\nXcursor.theme: Own\n";
        assert_eq!(resource(resources, "Xft.dpi"), Some("144"));
        assert_eq!(resource(resources, "Xcursor.size"), None);
    }

    #[test]
    fn wheels_are_found_among_the_devices() {
        let answer = Bytes::request(1, 0).word(0).short(1).short(0);
        let answer = answer.words(&[0; 5]);
        // Device 9 with a button and a wheel that counts 120 a step.
        let answer = answer.short(9).short(3).short(2).short(2).short(3).short(1);
        let answer = answer.text(b"Pad").short(1).short(2).short(9).short(0);
        let answer = answer.short(3).short(6).short(9).short(3).short(1).short(0);
        let answer = answer.words(&[0, 120, 0]);
        let wheels = wheels(&answer);
        let [wheel] = &wheels[..] else {
            panic!("one wheel");
        };
        assert_eq!((wheel.device, wheel.number, wheel.step), (9, 3, 120.));
        assert!(wheel.is_vertical);
    }

    #[test]
    fn numbers_of_a_device_come_in_their_order() {
        let mut event = Bytes(vec![0; 84]);
        event.0[52] = 1;
        event.0[54] = 1;
        let event = event.word(0).word(0b1010);
        let event = event.words(&[7, 0, 2, 1 << 31]);
        assert_eq!(value(&event, 1), Some(7.));
        assert_eq!(value(&event, 2), None);
        assert_eq!(value(&event, 3), Some(2.5));
        assert_eq!(value(&event, 33), None);
    }
}
