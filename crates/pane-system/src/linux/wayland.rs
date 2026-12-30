//! The window on Wayland.
use super::cursor;
use super::keymap::Keymap;
use super::wire::{Arg, Message, Wire};
use super::{Events, Screen, keystroke};
use crate::{Event, Keystroke, Modifiers, Options, WHEEL_STEP};
use Arg::{Int, Text, Uint};
use anyhow::{Context as _, Result, bail};
use std::fs::File;
use std::os::fd::{FromRawFd, RawFd};
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};
use veyveytool_pane_canvas::{Canvas, Rect};

/// What the window uses of the compositor. The first four are in every one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Compositor,
    Memory,
    Seat,
    Shell,
    Output,
    Decorations,
    Viewports,
    FractionalScales,
    CursorShapes,
    Exporter,
    Activation,
    // What these make.
    Registry,
    Sync,
    Surface,
    ShellSurface,
    TopLevel,
    Pointer,
    Keyboard,
    Buffer,
    Frame,
    FractionalScale,
    Exported,
    ActivationToken,
    /// Says nothing.
    Silent,
}

/// Their names, with the newest version this knows.
const GLOBALS: [(&str, Kind, u32); 11] = [
    ("wl_compositor", Kind::Compositor, 6),
    ("wl_shm", Kind::Memory, 1),
    ("wl_seat", Kind::Seat, 8),
    ("xdg_wm_base", Kind::Shell, 1),
    ("wl_output", Kind::Output, 2),
    ("zxdg_decoration_manager_v1", Kind::Decorations, 1),
    ("wp_viewporter", Kind::Viewports, 1),
    ("wp_fractional_scale_manager_v1", Kind::FractionalScales, 1),
    ("wp_cursor_shape_manager_v1", Kind::CursorShapes, 1),
    ("zxdg_exporter_v2", Kind::Exporter, 1),
    ("xdg_activation_v1", Kind::Activation, 1),
];

/// The id of the display, which is always there.
const DISPLAY: u32 = 1;
/// How many pictures there may be at once: on the screen, next, and one to draw.
const MOST_BUFFERS: usize = 3;

struct Object {
    id: u32,
    kind: Kind,
    /// What the compositor calls it, if it came from there.
    name: u32,
    version: u32,
}

/// A display.
struct Output {
    id: u32,
    scale: i32,
    /// Whether the parts of its pixels go from blue to red.
    is_bgr: bool,
}

/// Pixels that the compositor can read.
struct Buffer {
    id: u32,
    file: File,
    size: (usize, usize),
    /// Whether the compositor still reads it.
    is_shown: bool,
    /// Where it misses later pictures.
    behind: Vec<Rect>,
}

/// The cursors, where the compositor doesn't have them.
struct Cursors {
    scale: u32,
    surface: u32,
    /// The arrow and the hand, with the pixel that points.
    pictures: [Option<(Buffer, [u32; 2])>; 2],
}

/// A key that is held.
struct Held {
    key: u32,
    stroke: Keystroke,
    next: Instant,
}

pub(super) struct Wayland {
    wire: Wire,
    objects: Vec<Object>,
    surface: u32,
    viewport: Option<u32>,
    /// Before the scale.
    size: (f32, f32),
    scale: f32,
    /// What the next `configure` of the surface brings.
    next_size: Option<(f32, f32)>,
    is_configured: bool,
    /// The one that says when to draw again.
    frame: Option<u32>,
    buffers: Vec<Buffer>,
    /// The ids of the displays the window is on.
    on: Vec<u32>,
    outputs: Vec<Output>,
    keymap: Option<Keymap>,
    modifiers: Modifiers,
    has_keyboard: bool,
    held: Option<Held>,
    /// Between two repeats of a held key, and before the first.
    repeats: Option<(Duration, Duration)>,
    pointer: Option<u32>,
    /// Of when the mouse came, which goes with every change of its cursor.
    entered: Option<u32>,
    has_pointer: bool,
    shape: Option<u32>,
    cursors: Option<Cursors>,
    is_wheel: bool,
    /// How far up or down, and to the side if neither.
    scrolled: (f32, f32),
    exported: String,
    app_id: String,
}

/// A file that is only in memory.
pub(super) fn memory(size: usize) -> std::io::Result<File> {
    // SAFETY: the name ends with a zero.
    let fd = unsafe { libc::memfd_create(c"window".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the descriptor is new and nobody else has it.
    let file = unsafe { File::from_raw_fd(fd) };
    file.set_len(size as u64)?;
    Ok(file)
}

impl Wayland {
    pub fn open(options: &Options, events: &mut Events) -> Result<Self> {
        let mut this = Self {
            wire: Wire::connect()?,
            objects: Vec::new(),
            surface: 0,
            viewport: None,
            size: options.size,
            scale: 1.,
            next_size: None,
            is_configured: false,
            frame: None,
            buffers: Vec::new(),
            on: Vec::new(),
            outputs: Vec::new(),
            keymap: None,
            modifiers: Modifiers::default(),
            has_keyboard: false,
            held: None,
            repeats: Some((Duration::from_millis(40), Duration::from_millis(600))),
            pointer: None,
            entered: None,
            has_pointer: false,
            shape: None,
            cursors: None,
            is_wheel: false,
            scrolled: (0., 0.),
            exported: String::new(),
            app_id: options.app_id.clone(),
        };
        let registry = this.object(Kind::Registry);
        this.wire.send(DISPLAY, 1, [Uint(registry)]);
        // The globals come before the answer to this, and what they say first
        // before the answer to the next.
        this.wait_for_answer(events)?;
        this.create_window(options)?;
        while !this.is_configured {
            this.wait(events)?;
        }
        this.wait_for_answer(events)?;
        Ok(this)
    }

    fn object(&mut self, kind: Kind) -> u32 {
        let id = self.wire.new_id();
        self.objects.push(Object {
            id,
            kind,
            name: 0,
            version: 1,
        });
        id
    }

    fn global(&self, kind: Kind) -> Option<u32> {
        let mut objects = self.objects.iter();
        objects
            .find(|known| known.kind == kind)
            .map(|known| known.id)
    }

    fn version(&self, kind: Kind) -> u32 {
        let mut objects = self.objects.iter();
        let object = objects.find(|known| known.kind == kind);
        object.map_or(0, |object| object.version)
    }

    fn wait(&mut self, events: &mut Events) -> Result<()> {
        self.wire.flush()?;
        self.wire.read(true)?;
        self.handle_all(events)
    }

    fn wait_for_answer(&mut self, events: &mut Events) -> Result<()> {
        let sync = self.object(Kind::Sync);
        self.wire.send(DISPLAY, 0, [Uint(sync)]);
        while self.objects.iter().any(|object| object.id == sync) {
            self.wait(events)?;
        }
        Ok(())
    }

    fn create_window(&mut self, options: &Options) -> Result<()> {
        let missing = "The desktop is missing what a window needs";
        let compositor = self.global(Kind::Compositor).context(missing)?;
        self.global(Kind::Memory).context(missing)?;
        let shell = self.global(Kind::Shell).context(missing)?;
        self.surface = self.object(Kind::Surface);
        self.wire.send(compositor, 0, [Uint(self.surface)]);
        // Both or none: without the first a scale of 1.5 would look blurred.
        if let (Some(scales), Some(viewports)) = (
            self.global(Kind::FractionalScales),
            self.global(Kind::Viewports),
        ) {
            let scale = self.object(Kind::FractionalScale);
            self.wire.send(scales, 1, [Uint(scale), Uint(self.surface)]);
            let viewport = self.object(Kind::Silent);
            self.wire
                .send(viewports, 1, [Uint(viewport), Uint(self.surface)]);
            self.viewport = Some(viewport);
        }
        let shell_surface = self.object(Kind::ShellSurface);
        self.wire
            .send(shell, 2, [Uint(shell_surface), Uint(self.surface)]);
        let top_level = self.object(Kind::TopLevel);
        self.wire.send(shell_surface, 1, [Uint(top_level)]);
        self.wire.send(top_level, 2, [Text(&options.title)]);
        self.wire.send(top_level, 3, [Text(&self.app_id)]);
        if let Some((width, height)) = options.least {
            self.wire
                .send(top_level, 8, [Int(width as i32), Int(height as i32)]);
        }
        if let Some(decorations) = self.global(Kind::Decorations) {
            let decoration = self.object(Kind::Silent);
            self.wire
                .send(decorations, 1, [Uint(decoration), Uint(top_level)]);
            // The desktop draws the title bar.
            self.wire.send(decoration, 1, [Uint(2)]);
        }
        if let Some(exporter) = self.global(Kind::Exporter) {
            let exported = self.object(Kind::Exported);
            self.wire
                .send(exporter, 1, [Uint(exported), Uint(self.surface)]);
        }
        self.wire.send(self.surface, 6, []);
        Ok(())
    }

    fn handle_all(&mut self, events: &mut Events) -> Result<()> {
        while let Some(message) = self.wire.next() {
            self.handle(message, events)?;
        }
        Ok(())
    }

    fn handle(&mut self, mut message: Message, events: &mut Events) -> Result<()> {
        let id = message.object;
        if id == DISPLAY {
            return self.handle_display(message);
        }
        let object = self.objects.iter().find(|object| object.id == id);
        let Some(kind) = object.map(|object| object.kind) else {
            return Ok(());
        };
        match (kind, message.code) {
            (Kind::Registry, 0) => self.bind(id, &mut message),
            (Kind::Registry, 1) => {
                let name = message.uint();
                self.objects.retain(|object| object.name != name);
            }
            (Kind::Sync, _) => self.objects.retain(|object| object.id != id),
            (Kind::Seat, 0) => self.use_seat(id, message.uint()),
            (Kind::Shell, _) => self.wire.send(id, 3, [Uint(message.uint())]),
            (Kind::Output, 0) => {
                const BGR: i32 = 3;
                // Its place and size.
                let _: [i32; 4] = std::array::from_fn(|_| message.int());
                self.output(id).is_bgr = message.int() == BGR;
            }
            (Kind::Output, 2) => self.follow_outputs(events),
            (Kind::Output, 3) => self.output(id).scale = message.int(),
            (Kind::Surface, 0) => {
                self.on.push(message.uint());
                self.follow_outputs(events);
            }
            (Kind::Surface, 1) => {
                let output = message.uint();
                self.on.retain(|on| *on != output);
                self.follow_outputs(events);
            }
            (Kind::Surface, 2) if self.viewport.is_none() => {
                self.set_scale(message.int().max(1) as f32, events);
            }
            (Kind::FractionalScale, _) => {
                self.set_scale(message.uint().max(1) as f32 / 120., events);
            }
            (Kind::TopLevel, 0) => {
                let (width, height) = (message.int(), message.int());
                let is_given = width > 0 && height > 0;
                self.next_size = is_given.then_some((width as f32, height as f32));
            }
            (Kind::TopLevel, 1) => events.push_back(Event::Close),
            (Kind::ShellSurface, _) => {
                self.wire.send(id, 4, [Uint(message.uint())]);
                self.is_configured = true;
                if let Some(size) = self.next_size.take()
                    && size != self.size
                {
                    self.size = size;
                    events.push_back(Event::Changed);
                }
            }
            (Kind::Frame, _) => {
                self.objects.retain(|object| object.id != id);
                self.frame = None;
            }
            (Kind::Buffer, _) => {
                let mut buffers = self.buffers.iter_mut();
                if let Some(buffer) = buffers.find(|buffer| buffer.id == id) {
                    buffer.is_shown = false;
                }
            }
            (Kind::Exported, _) => self.exported = message.text(),
            (Kind::ActivationToken, _) => {
                let token = message.text();
                if let Some(activation) = self.global(Kind::Activation) {
                    let surface = Uint(self.surface);
                    self.wire.send(activation, 2, [Text(&token), surface]);
                }
                self.wire.send(id, 4, []);
            }
            (Kind::Pointer, _) => self.handle_pointer(message, events),
            (Kind::Keyboard, _) => self.handle_keyboard(message, events),
            _ => {}
        }
        Ok(())
    }

    fn handle_display(&mut self, mut message: Message) -> Result<()> {
        if message.code == 0 {
            let (object, code) = (message.uint(), message.uint());
            let object = self.objects.iter().find(|known| known.id == object);
            let kind = object.map(|object| object.kind);
            bail!("{} ({kind:?}, {code})", message.text());
        }
        let id = message.uint();
        self.objects.retain(|object| object.id != id);
        self.wire.forget(id);
        Ok(())
    }

    fn bind(&mut self, registry: u32, message: &mut Message) {
        let (name, interface, version) = (message.uint(), message.text(), message.uint());
        let Some((_, kind, newest)) = GLOBALS.iter().find(|(known, ..)| *known == interface) else {
            return;
        };
        let version = version.min(*newest);
        let id = self.object(*kind);
        let arguments = [Uint(name), Text(&interface), Uint(version), Uint(id)];
        self.wire.send(registry, 0, arguments);
        if let Some(object) = self.objects.last_mut() {
            (object.name, object.version) = (name, version);
        }
    }

    /// Asks for the mouse and the keyboard, once there are any.
    fn use_seat(&mut self, seat: u32, has: u32) {
        if has & 1 == 0
            && let Some(pointer) = self.pointer.take()
        {
            self.wire.send(pointer, 1, []);
            (self.entered, self.shape) = (None, None);
        }
        if has & 1 != 0 && self.pointer.is_none() {
            let pointer = self.object(Kind::Pointer);
            self.wire.send(seat, 0, [Uint(pointer)]);
            self.pointer = Some(pointer);
            if let Some(shapes) = self.global(Kind::CursorShapes) {
                let shape = self.object(Kind::Silent);
                self.wire.send(shapes, 1, [Uint(shape), Uint(pointer)]);
                self.shape = Some(shape);
            }
        }
        if has & 2 != 0 && self.global(Kind::Keyboard).is_none() {
            let keyboard = self.object(Kind::Keyboard);
            self.wire.send(seat, 1, [Uint(keyboard)]);
        }
    }

    fn output(&mut self, id: u32) -> &mut Output {
        let place = self.outputs.iter().position(|output| output.id == id);
        let place = place.unwrap_or_else(|| {
            self.outputs.push(Output {
                id,
                scale: 1,
                is_bgr: false,
            });
            self.outputs.len() - 1
        });
        &mut self.outputs[place]
    }

    /// Takes the largest scale of the displays the window is on, where the
    /// compositor doesn't say which one it wants.
    fn follow_outputs(&mut self, events: &mut Events) {
        events.push_back(Event::Changed);
        if self.viewport.is_none() && self.version(Kind::Compositor) < 6 {
            let outputs = self.outputs.iter();
            let on = outputs.filter(|output| self.on.contains(&output.id));
            let scale = on.map(|output| output.scale).max().unwrap_or(1);
            self.set_scale(scale.max(1) as f32, events);
        }
    }

    fn set_scale(&mut self, scale: f32, events: &mut Events) {
        if self.scale != scale {
            self.scale = scale;
            events.push_back(Event::Changed);
        }
    }

    fn handle_pointer(&mut self, mut message: Message, events: &mut Events) {
        const LEFT_BUTTON: u32 = 0x110;
        match message.code {
            0 => {
                self.entered = Some(message.uint());
                message.uint();
                self.show_cursor();
                let at = (message.fixed(), message.fixed());
                events.push_back(Event::Pointer(Some(at)));
            }
            1 => {
                self.entered = None;
                events.push_back(Event::Pointer(None));
            }
            2 => {
                message.uint();
                let at = (message.fixed(), message.fixed());
                events.push_back(Event::Pointer(Some(at)));
            }
            3 => {
                message.uint();
                message.uint();
                if message.uint() == LEFT_BUTTON {
                    let is_down = message.uint() == 1;
                    let event = if is_down {
                        Event::Press
                    } else {
                        Event::Release
                    };
                    events.push_back(event);
                }
            }
            4 if !self.is_wheel => {
                message.uint();
                // Fingers on a touchpad go three times as far as they say.
                self.scroll(message.uint(), message.fixed() * -3.);
            }
            5 => {
                self.is_wheel = false;
                let (down, aside) = std::mem::take(&mut self.scrolled);
                let by = if down == 0. { aside } else { down };
                if by != 0. {
                    events.push_back(Event::Scroll(by));
                }
            }
            6 => self.is_wheel = message.uint() == 0,
            // Whole steps of a wheel, and since version 8 parts of them.
            8 => self.scroll(message.uint(), message.int() as f32 * -WHEEL_STEP),
            9 => self.scroll(message.uint(), message.int() as f32 / 120. * -WHEEL_STEP),
            _ => {}
        }
    }

    fn scroll(&mut self, axis: u32, by: f32) {
        if axis == 0 {
            self.scrolled.0 += by;
        } else {
            self.scrolled.1 += by;
        }
    }

    fn handle_keyboard(&mut self, mut message: Message, events: &mut Events) {
        match message.code {
            0 => {
                message.uint();
                let size = message.uint();
                let file = self.wire.file().map(File::from);
                self.keymap = file.and_then(|file| Keymap::read(&file, size));
            }
            1 => self.has_keyboard = true,
            2 => {
                self.has_keyboard = false;
                self.held = None;
            }
            3 => {
                message.uint();
                message.uint();
                self.key(message.uint(), message.uint() == 1, events);
            }
            4 => {
                message.uint();
                let state = std::array::from_fn(|_| message.uint());
                if let Some(keymap) = &mut self.keymap {
                    keymap.update(state);
                    self.modifiers = keymap.modifiers();
                }
            }
            5 => {
                let (rate, delay) = (message.int(), message.int());
                let delay = Duration::from_millis(u64::from(delay.max(0).cast_unsigned()));
                self.repeats =
                    (rate > 0).then(|| (Duration::from_secs(1) / rate.cast_unsigned(), delay));
            }
            _ => {}
        }
    }

    fn key(&mut self, key: u32, is_down: bool, events: &mut Events) {
        let symbol = self.keymap.as_ref().map(|keymap| keymap.symbol(key));
        let Some(stroke) = symbol.and_then(|symbol| keystroke(symbol, self.modifiers)) else {
            return;
        };
        if !is_down {
            self.held.take_if(|held| held.key == key);
            events.push_back(Event::KeyUp(stroke));
            return;
        }
        events.push_back(Event::KeyDown(stroke));
        self.held = self.repeats.map(|(_, delay)| Held {
            key,
            stroke,
            next: Instant::now() + delay,
        });
    }

    fn show_cursor(&mut self) {
        let (Some(entered), Some(pointer)) = (self.entered, self.pointer) else {
            return;
        };
        if let Some(shape) = self.shape {
            let cursor = if self.has_pointer { 4 } else { 1 };
            self.wire.send(shape, 1, [Uint(entered), Uint(cursor)]);
            return;
        }
        // Cursors have no scale of their own in between.
        let scale = self.scale.ceil() as u32;
        if (self.cursors.as_ref()).is_none_or(|cursors| cursors.scale != scale) {
            self.cursors = self.load_cursors(scale);
        }
        let Some(cursors) = &self.cursors else { return };
        let Some((buffer, hot)) = &cursors.pictures[usize::from(self.has_pointer)] else {
            return;
        };
        let (surface, buffer) = (cursors.surface, buffer.id);
        let [x, y] = hot.map(|at| Int((at / scale) as i32));
        self.wire
            .send(pointer, 0, [Uint(entered), Uint(surface), x, y]);
        self.wire.send(surface, 8, [Int(scale as i32)]);
        self.wire.send(surface, 1, [Uint(buffer), Int(0), Int(0)]);
        self.wire
            .send(surface, 2, [Int(0), Int(0), Int(i32::MAX), Int(i32::MAX)]);
        self.wire.send(surface, 6, []);
    }

    fn load_cursors(&mut self, scale: u32) -> Option<Cursors> {
        let compositor = self.global(Kind::Compositor)?;
        let surface = self.object(Kind::Silent);
        self.wire.send(compositor, 0, [Uint(surface)]);
        let pictures =
            cursor::load("default", cursor::size().unwrap_or(24) * scale).map(|picture| {
                let picture = picture?;
                // Unlike the window they have an alpha channel.
                let buffer = self.buffer((picture.width, picture.height), 0)?;
                let written = buffer.file.write_all_at(as_bytes(&picture.pixels), 0);
                written.ok().map(|()| (buffer, picture.hot))
            });
        Some(Cursors {
            scale,
            surface,
            pictures,
        })
    }

    /// Shared memory for a picture, whose pixels have 4 bytes.
    fn buffer(&mut self, (width, height): (usize, usize), format: u32) -> Option<Buffer> {
        let memory_global = self.global(Kind::Memory)?;
        let size = width * height * 4;
        let file = memory(size).ok()?;
        let pool = self.object(Kind::Silent);
        let copy = file.try_clone().ok()?;
        let arguments = [Uint(pool), Arg::File(copy.into()), Int(size as i32)];
        self.wire.send(memory_global, 0, arguments);
        let id = self.object(Kind::Buffer);
        let arguments = [
            Uint(id),
            Int(0),
            Int(width as i32),
            Int(height as i32),
            Int(width as i32 * 4),
            Uint(format),
        ];
        self.wire.send(pool, 0, arguments);
        self.wire.send(pool, 1, []);
        Some(Buffer {
            id,
            file,
            size: (width, height),
            is_shown: false,
            behind: vec![Rect::new(0., 0., width as f32, height as f32)],
        })
    }

    /// Puts the picture into a buffer that nobody reads.
    fn fill(&mut self, canvas: &Canvas, changed: &[Rect]) -> Option<u32> {
        /// Red, green and blue in a `u32`, with nothing in the highest byte.
        const OPAQUE: u32 = 1;
        let size = (canvas.width, canvas.height);
        let buffers = std::mem::take(&mut self.buffers).into_iter();
        let (kept, old): (Vec<_>, Vec<_>) = buffers.partition(|buffer| buffer.size == size);
        self.buffers = kept;
        for buffer in old {
            self.wire.send(buffer.id, 0, []);
        }
        for buffer in &mut self.buffers {
            buffer.behind.extend(changed);
        }
        let place = self.buffers.iter().position(|buffer| !buffer.is_shown);
        let place = match place {
            Some(place) => place,
            None => {
                let buffer = self.buffer(size, OPAQUE)?;
                self.buffers.push(buffer);
                self.buffers.len() - 1
            }
        };
        let buffer = &mut self.buffers[place];
        buffer.is_shown = true;
        for area in std::mem::take(&mut buffer.behind) {
            let columns = area.left as usize..area.right as usize;
            for row in area.top as usize..area.bottom as usize {
                let start = row * canvas.width + columns.start;
                let pixels = &canvas.pixels[start..row * canvas.width + columns.end];
                let _ = buffer.file.write_all_at(as_bytes(pixels), start as u64 * 4);
            }
        }
        Some(buffer.id)
    }
}

fn as_bytes(pixels: &[u32]) -> &[u8] {
    // SAFETY: the bytes are those of the pixels, borrowed for as long; bytes need
    // no alignment and have no invalid values.
    unsafe { std::slice::from_raw_parts(pixels.as_ptr().cast(), size_of_val(pixels)) }
}

impl Screen for Wayland {
    fn fd(&self) -> RawFd {
        self.wire.fd()
    }

    fn flush(&mut self) -> Result<()> {
        self.wire.flush()
    }

    fn read(&mut self, events: &mut Events) -> Result<()> {
        self.wire.read(false)?;
        self.handle_all(events)
    }

    fn deadline(&self) -> Option<Instant> {
        self.held.as_ref().map(|held| held.next)
    }

    fn tick(&mut self, events: &mut Events) {
        let (Some(held), Some((interval, _))) = (&mut self.held, self.repeats) else {
            return;
        };
        if held.next <= Instant::now() {
            held.next += interval;
            events.push_back(Event::KeyDown(held.stroke));
        }
    }

    fn is_ready(&mut self) -> bool {
        let shown = self.buffers.iter().filter(|buffer| buffer.is_shown);
        self.is_configured && self.frame.is_none() && shown.count() < MOST_BUFFERS
    }

    fn show(&mut self, canvas: &Canvas, changed: &[Rect]) {
        let frame = self.object(Kind::Frame);
        self.wire.send(self.surface, 3, [Uint(frame)]);
        self.frame = Some(frame);
        if !changed.is_empty()
            && let Some(buffer) = self.fill(canvas, changed)
        {
            if let Some(viewport) = self.viewport {
                let (width, height) = (self.size.0 as i32, self.size.1 as i32);
                self.wire.send(viewport, 2, [Int(width), Int(height)]);
            } else {
                self.wire.send(self.surface, 8, [Int(self.scale as i32)]);
            }
            self.wire
                .send(self.surface, 1, [Uint(buffer), Int(0), Int(0)]);
            for area in changed {
                let (width, height) = (area.width() as i32, area.height() as i32);
                let area = [
                    Int(area.left as i32),
                    Int(area.top as i32),
                    Int(width),
                    Int(height),
                ];
                self.wire.send(self.surface, 9, area);
            }
        }
        self.wire.send(self.surface, 6, []);
    }

    fn point(&mut self, has_pointer: bool) {
        if self.has_pointer != has_pointer {
            self.has_pointer = has_pointer;
            self.show_cursor();
        }
    }

    /// Asks to be in front. Desktops that decide that themselves at least end
    /// showing that the program starts.
    fn activate(&mut self) {
        if let Some(activation) = self.global(Kind::Activation) {
            let token = self.object(Kind::ActivationToken);
            self.wire.send(activation, 1, [Uint(token)]);
            self.wire.send(token, 1, [Text(&self.app_id)]);
            self.wire.send(token, 2, [Uint(self.surface)]);
            self.wire.send(token, 3, []);
        }
    }

    fn size(&self) -> (usize, usize) {
        let pixels = |length: f32| (length * self.scale).round() as usize;
        (pixels(self.size.0), pixels(self.size.1))
    }

    fn scale(&self) -> f32 {
        self.scale
    }

    fn is_bgr(&self) -> bool {
        let outputs = self.outputs.iter();
        let mut on = outputs.filter(|output| self.on.contains(&output.id));
        on.next().is_some_and(|output| output.is_bgr)
    }

    fn has_keyboard(&self) -> bool {
        self.has_keyboard
    }

    fn name(&self) -> String {
        if self.exported.is_empty() {
            String::new()
        } else {
            format!("wayland:{}", self.exported)
        }
    }
}
