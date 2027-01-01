//! veyveytool's overlay DLL. Loaded into a game, it hooks the swap chain's
//! `Present` through hudhook (DX11 or DX12) and redraws the newest frame the
//! app published into [`VEYVEYTOOL_OVERLAY`] on Dear ImGui's background draw
//! list. It never opens an ImGui window, never takes the mouse or keyboard
//! unless the app asks it to block them, and draws nothing when the buffer
//! holds anything it does not understand.
//!
//! Each present it also writes an input sample (see
//! `veyveytool_overlay::input`) for the app's camera tool.
#![cfg(windows)]

use hudhook::imgui::{self, Context, Io, Ui, sys};
use hudhook::windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, WPARAM};
use hudhook::{ImguiRenderLoop, MessageFilter, RenderContext};
use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering, fence};
use std::time::{Duration, Instant};
use veyveytool_overlay::input::write_input;
use veyveytool_overlay::protocol::{self as p, Backend, DllState, header};
use veyveytool_overlay::render::{self, Painter};
use veyveytool_overlay::{Color, InputState, Mat4, Pad, Poll, Projection, Reader, Vec2};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTHEADER, RID_INPUT, RIM_TYPEMOUSE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, WM_INPUT, WM_MOUSEHWHEEL, WM_MOUSEWHEEL,
};
use windows::core::w;

mod block;
mod fonts;
mod mouse;
mod pointer;
#[cfg(test)]
mod tests;
mod typing;

/// The shared buffer. The app finds it through this export: module base (from
/// the process's module list) + the export's RVA (from the DLL file).
#[repr(C, align(64))]
pub struct Shared(UnsafeCell<[u8; p::BUFFER_SIZE]>);

// SAFETY: every access goes through volatile reads/writes with fences, and
// torn data is detected by the sequence protocol.
unsafe impl Sync for Shared {}

#[unsafe(no_mangle)]
pub static VEYVEYTOOL_OVERLAY: Shared = Shared(UnsafeCell::new([0; p::BUFFER_SIZE]));

fn base() -> *mut u8 {
    VEYVEYTOOL_OVERLAY.0.get().cast()
}

/// Copy buffer bytes; anything outside the buffer reads as zero.
fn read(offset: usize, out: &mut [u8]) {
    for (i, byte) in out.iter_mut().enumerate() {
        let at = offset.saturating_add(i);
        *byte = if at < p::BUFFER_SIZE {
            // SAFETY: `at` is checked against the buffer size.
            unsafe { base().add(at).read_volatile() }
        } else {
            0
        };
    }
    fence(Ordering::Acquire);
}

fn write(offset: usize, bytes: &[u8]) {
    fence(Ordering::Release);
    for (i, &byte) in bytes.iter().enumerate() {
        let at = offset + i;
        if at < p::BUFFER_SIZE {
            // SAFETY: bounds checked; the buffer lives for the whole process.
            unsafe { base().add(at).write_volatile(byte) };
        }
    }
}

fn read_u32(offset: usize) -> u32 {
    let mut b = [0; 4];
    read(offset, &mut b);
    u32::from_le_bytes(b)
}

fn write_u32(offset: usize, v: u32) {
    write(offset, &v.to_le_bytes());
}

fn init_header() {
    let image = p::header_image(p::DEFAULT_SLOT_SIZE);
    // Everything but the magic first, so a reader never sees a valid magic
    // over a half-written header.
    write(8, &image[8..]);
    write(0, &image[..8]);
}

/// Read the game's own memory without risking an access violation.
fn read_game(address: u64, out: &mut [u8]) -> bool {
    if address == 0 {
        return false;
    }
    let mut done = 0usize;
    // SAFETY: ReadProcessMemory fails instead of faulting on bad addresses.
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            address as _,
            out.as_mut_ptr().cast(),
            out.len(),
            Some(&mut done),
        )
    };
    ok.is_ok() && done == out.len()
}

fn read_game_u64(address: u64) -> Option<u64> {
    let mut b = [0; 8];
    read_game(address, &mut b).then(|| u64::from_le_bytes(b))
}

fn read_game_f32(address: u64) -> Option<f32> {
    let mut b = [0; 4];
    read_game(address, &mut b).then(|| f32::from_le_bytes(b))
}

// Mouse movement and wheel seen through the window procedure since the last
// sample (raw input counts; 120 units per wheel notch).
static RAW_DX: AtomicI32 = AtomicI32::new(0);
static RAW_DY: AtomicI32 = AtomicI32::new(0);
static RAW_SEEN: AtomicBool = AtomicBool::new(false);
static WHEEL: AtomicI32 = AtomicI32::new(0);
static HWHEEL: AtomicI32 = AtomicI32::new(0);

struct DrawPainter<'ui> {
    list: imgui::DrawListMut<'ui>,
    raw: *mut sys::ImDrawList,
    fonts: &'ui mut fonts::Fonts,
}

fn col(c: Color) -> imgui::ImColor32 {
    imgui::ImColor32::from_bits(c.0)
}

impl Painter for DrawPainter<'_> {
    fn line(&mut self, a: Vec2, b: Vec2, color: Color, thickness: f32) {
        self.list
            .add_line(a, b, col(color))
            .thickness(thickness)
            .build();
    }

    fn polyline(&mut self, points: &[Vec2], color: Color, thickness: f32, closed: bool) {
        let mut pts = points.to_vec();
        if closed && let Some(&first) = pts.first() {
            pts.push(first);
        }
        self.list
            .add_polyline(pts, col(color))
            .thickness(thickness)
            .build();
    }

    fn fill_convex(&mut self, points: &[Vec2], color: Color) {
        self.list
            .add_polyline(points.to_vec(), col(color))
            .filled(true)
            .build();
    }

    fn circle(
        &mut self,
        center: Vec2,
        radius: f32,
        color: Color,
        thickness: f32,
        segments: u32,
        filled: bool,
    ) {
        self.list
            .add_circle(center, radius, col(color))
            .thickness(thickness)
            .num_segments(segments)
            .filled(filled)
            .build();
    }

    fn rect(
        &mut self,
        min: Vec2,
        max: Vec2,
        color: Color,
        thickness: f32,
        rounding: f32,
        filled: bool,
    ) {
        self.list
            .add_rect(min, max, col(color))
            .thickness(thickness)
            .rounding(rounding)
            .filled(filled)
            .build();
    }

    fn text(&mut self, position: Vec2, color: Color, size: f32, text: &str, has_shadow: bool) {
        self.fonts.note(size);
        let font = self.fonts.find(size);
        let range = text.as_bytes().as_ptr_range();
        let shadow = Color::BLACK.with_alpha(color.to_rgba()[3] / 4 * 3);
        let passes = [([1., 1.], shadow), ([0., 0.], color)];
        for (offset, c) in &passes[usize::from(!has_shadow)..] {
            let pos = sys::ImVec2 {
                x: position[0] + offset[0],
                y: position[1] + offset[1],
            };
            // SAFETY: the draw list and font belong to the current frame.
            unsafe {
                sys::ImDrawList_AddText_FontPtr(
                    self.raw,
                    font.raw,
                    font.size,
                    pos,
                    c.0,
                    range.start.cast(),
                    range.end.cast(),
                    0.,
                    std::ptr::null(),
                );
            }
        }
    }

    fn text_size(&self, size: f32, text: &str) -> Vec2 {
        let range = text.as_bytes().as_ptr_range();
        let font = self.fonts.find(size);
        let mut out = sys::ImVec2 { x: 0., y: 0. };
        // SAFETY: as above.
        unsafe {
            sys::ImFont_CalcTextSizeA(
                &mut out,
                font.raw,
                font.size,
                f32::MAX,
                0.,
                range.start.cast(),
                range.end.cast(),
                std::ptr::null_mut(),
            );
        }
        [out.x, out.y]
    }
}

/// A key that is listened for while the game has the focus.
#[derive(Default)]
struct Watched {
    key: u32,
    is_down: bool,
    presses: u32,
}

impl Watched {
    /// Counts when the key goes down. `is_held` tells which keys are.
    fn look(&mut self, key: u32, is_front: bool, is_held: impl Fn(u8) -> bool) {
        // Control, Shift, Alt and the Windows keys.
        const MODIFIERS: [&[u8]; 4] = [&[0x11], &[0x10], &[0x12], &[0x5b, 0x5c]];
        let vk = key as u8;
        let is_alone = key & p::WATCH_ALONE != 0;
        let has = |(at, keys): (usize, &&[u8])| {
            keys.iter().any(|key| is_held(*key)) == (key & p::WATCH_CONTROL << at != 0)
        };
        let is_down = vk != 0
            && is_front
            && is_held(vk)
            && (is_alone || MODIFIERS.iter().enumerate().all(has));
        // A key that is held already wasn't pressed for this.
        let is_new = std::mem::replace(&mut self.key, key) != key;
        let was_down = std::mem::replace(&mut self.is_down, is_down);
        if is_down && !was_down && !is_new {
            self.presses = self.presses.wrapping_add(1);
        }
    }
}

struct Overlay {
    backend: Backend,
    reader: Reader,
    frames: u32,
    /// When the current frame was first seen, for its TTL.
    seen: Option<((u32, u32), Instant)>,
    /// The app's last sign of life, and when it came.
    beat: (u32, Instant),
    /// The `CONTROL_BLOCK_*` flags in force.
    blocks: u32,
    input_seq: u32,
    last_cursor: Option<[f32; 2]>,
    pad_index: Option<u32>,
    next_pad_probe: Instant,
    qpc_frequency: i64,
    module: usize,
    mouse: mouse::Mouse,
    blocker: block::Blocker,
    pointer: pointer::Pointer,
    fonts: fonts::Fonts,
    /// The key the app waits for, and how often it was pressed.
    watched: Watched,
    typing: typing::Typing,
    /// How many characters were typed.
    typed: u32,
}

impl Overlay {
    fn new(backend: Backend, module: HINSTANCE) -> Self {
        let mut frequency = 0;
        // SAFETY: plain out-parameter call.
        let _ = unsafe { QueryPerformanceFrequency(&mut frequency) };
        Self {
            backend,
            reader: Reader::new(),
            frames: 0,
            seen: None,
            beat: (read_u32(header::BEAT), Instant::now()),
            blocks: 0,
            input_seq: 0,
            last_cursor: None,
            pad_index: None,
            next_pad_probe: Instant::now(),
            qpc_frequency: frequency,
            module: module.0 as usize,
            mouse: mouse::Mouse::default(),
            blocker: block::Blocker::default(),
            pointer: pointer::Pointer::default(),
            fonts: fonts::Fonts::default(),
            watched: Watched::default(),
            typing: typing::Typing::default(),
            typed: 0,
        }
    }

    /// Tells the app what is typed while it has the keyboard.
    fn hear_typing(&mut self, state: &InputState, window: Option<HWND>) {
        let has_keyboard = self.blocks & p::CONTROL_BLOCK_KEYBOARD != 0;
        let text = (self.typing).look(state, window.filter(|_| has_keyboard));
        for c in text.chars() {
            let at = self.typed as usize % p::TYPED_KEPT;
            write_u32(header::TYPED_TEXT + at * 4, c.into());
            self.typed = self.typed.wrapping_add(1);
            write_u32(header::TYPED, self.typed);
        }
    }

    /// What to keep from the game: nothing once the app is gone.
    fn wanted_blocks(&mut self, control: u32) -> u32 {
        let beat = read_u32(header::BEAT);
        if beat != self.beat.0 {
            self.beat = (beat, Instant::now());
        }
        if self.beat.1.elapsed() < Duration::from_millis(p::BEAT_MS) {
            control & p::CONTROL_BLOCK_ALL
        } else {
            0
        }
    }

    fn sample_input(&mut self, io: &Io, control: u32) {
        let mut state = InputState {
            frame: self.frames,
            qpc_frequency: self.qpc_frequency,
            ..Default::default()
        };
        // SAFETY: plain Win32 calls with out-parameters.
        unsafe {
            let _ = QueryPerformanceCounter(&mut state.qpc);
        }
        let window = front_window();
        if window.is_some() {
            state.flags |= p::INPUT_FOREGROUND;
        }
        let key = read_u32(header::WATCH);
        (self.watched).look(key, window.is_some(), is_held);
        write_u32(header::PRESSES, self.watched.presses);
        if control & p::CONTROL_SAMPLE_INPUT == 0 {
            let module = HINSTANCE(self.module as _);
            self.mouse.follow(module, false);
            self.pointer.borrow(false, HWND::default());
            self.blocker.block(module, 0);
            self.last_cursor = None;
            self.hear_typing(&state, None);
            write_input(&mut self.input_seq, &state, |offset, bytes| {
                write(p::INPUT_OFFSET + offset, bytes)
            });
            return;
        }
        let cursor = io.mouse_pos;
        let cursor = (cursor[0].is_finite() && cursor[0] > -1e6).then_some(cursor);
        state.cursor = cursor.unwrap_or([-1., -1.]);
        let (dx, dy) = (
            RAW_DX.swap(0, Ordering::Relaxed),
            RAW_DY.swap(0, Ordering::Relaxed),
        );
        let is_raw = RAW_SEEN.load(Ordering::Relaxed);
        let has_mouse = self.blocks & p::CONTROL_BLOCK_MOUSE != 0;
        let module = HINSTANCE(self.module as _);
        self.blocker.block(module, self.blocks);
        let borrows = has_mouse && control & p::CONTROL_POINTER != 0;
        (self.pointer).borrow(borrows, window.unwrap_or_default());
        let borrows = borrows && self.pointer.is_borrowing();
        (self.mouse).follow(module, has_mouse && !is_raw && !borrows);
        let pushed = (dx.unsigned_abs().saturating_add(dy.unsigned_abs()))
            .saturating_add(block::take_pushed());
        if let Some(place) = self.pointer.place(io.display_size, pushed) {
            state.flags |= p::INPUT_POINTER;
            state.cursor = place;
        }
        if is_raw {
            state.flags |= p::INPUT_MOUSE_RAW;
            state.mouse_delta = [dx, dy];
        } else if self.mouse.is_following() {
            state.mouse_delta = self.mouse.take();
        } else if let (Some(now), Some(last), true) = (cursor, self.last_cursor, io.mouse_down[1]) {
            // Without raw input the cursor is the only source, and games warp it
            // back to the centre every frame; only a right-button drag counts as
            // looking around, so a parked mouse never turns the camera.
            state.mouse_delta = [
                (now[0] - last[0]).round() as i32,
                (now[1] - last[1]).round() as i32,
            ];
        }
        self.last_cursor = cursor;
        state.wheel = [
            WHEEL.swap(0, Ordering::Relaxed) as f32 / 120.,
            HWHEEL.swap(0, Ordering::Relaxed) as f32 / 120.,
        ];
        state.flags |= p::INPUT_SAMPLED;
        for vk in (1..=254u8).filter(|vk| is_held(*vk)) {
            state.set_key(vk, true);
        }
        // VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2.
        for (bit, vk) in [1u8, 2, 4, 5, 6].into_iter().enumerate() {
            if state.key(vk) {
                state.mouse_buttons |= 1 << bit;
            }
        }
        self.hear_typing(&state, window);
        state.pad = self.sample_pad();
        write_input(&mut self.input_seq, &state, |offset, bytes| {
            write(p::INPUT_OFFSET + offset, bytes)
        });
    }

    /// The first connected pad. Probing empty slots is slow on Windows, so
    /// they are retried once a second.
    fn sample_pad(&mut self) -> Option<Pad> {
        let poll = |index: u32| {
            let mut state = XINPUT_STATE::default();
            // SAFETY: plain out-parameter call.
            let answer = block::unblocked(|| unsafe { XInputGetState(index, &mut state) });
            (answer == 0).then_some(state)
        };
        let found = match self.pad_index {
            Some(index) => poll(index).map(|s| (index, s)),
            None => None,
        };
        let found = found.or_else(|| {
            if Instant::now() < self.next_pad_probe {
                return None;
            }
            self.next_pad_probe = Instant::now() + Duration::from_secs(1);
            (0..4).find_map(|index| poll(index).map(|s| (index, s)))
        });
        self.pad_index = found.map(|(index, _)| index);
        found.map(|(index, s)| {
            let g = s.Gamepad;
            Pad {
                index,
                buttons: g.wButtons.0,
                left_trigger: g.bLeftTrigger,
                right_trigger: g.bRightTrigger,
                left_stick: [g.sThumbLX, g.sThumbLY],
                right_stick: [g.sThumbRX, g.sThumbRY],
            }
        })
    }

    fn view_proj(projection: Projection, display: Vec2) -> Option<Mat4> {
        let aspect = display[0] / display[1].max(1.);
        match projection {
            Projection::None => None,
            Projection::Matrix(m) => Some(m),
            Projection::Remote(remote) => {
                let camera = remote.resolve(read_game_u64)?;
                let mut raw = [0u8; 64];
                if !read_game(camera.wrapping_add(remote.matrix_offset.into()), &mut raw) {
                    return None;
                }
                let mut rows = [[0f32; 4]; 4];
                for (i, v) in rows.iter_mut().flatten().enumerate() {
                    *v = f32::from_le_bytes(raw[i * 4..i * 4 + 4].try_into().unwrap());
                }
                let fov = remote
                    .fov_offset
                    .and_then(|o| read_game_f32(camera.wrapping_add_signed(o.into())));
                remote.view_proj(rows, fov, aspect)
            }
        }
    }

    fn draw(&mut self, ui: &Ui) {
        let display = ui.io().display_size;
        let state = match self.reader.poll(read) {
            Poll::NoHeader | Poll::Empty => DllState::Idle,
            Poll::Invalid(_) => DllState::Invalid,
            Poll::Updated | Poll::Unchanged | Poll::Torn => DllState::Drawing,
        };
        let Some(image) = self.reader.frame().filter(|_| state == DllState::Drawing) else {
            write_u32(header::DLL_STATE, state.to_u32());
            write_u32(header::DLL_DRAWN, 0);
            return;
        };
        let key = self.reader.key().unwrap_or_default();
        let since = match self.seen {
            Some((k, at)) if k == key => at,
            _ => {
                let now = Instant::now();
                self.seen = Some((key, now));
                now
            }
        };
        let ttl = render::ttl_ms(image);
        if ttl != 0 && since.elapsed() > Duration::from_millis(ttl.into()) {
            write_u32(header::DLL_STATE, DllState::Expired.to_u32());
            write_u32(header::DLL_DRAWN, 0);
            return;
        }
        let view_proj = render::projection(image)
            .ok()
            .and_then(|pr| Self::view_proj(pr, display));
        let mut painter = DrawPainter {
            list: ui.get_background_draw_list(),
            // SAFETY: inside a frame, the background list exists.
            raw: unsafe { sys::igGetBackgroundDrawList() },
            fonts: &mut self.fonts,
        };
        let (state, drawn) = match render::render(image, view_proj.as_ref(), display, &mut painter)
        {
            Ok(n) => (DllState::Drawing, n as u32),
            Err(_) => (DllState::Invalid, 0),
        };
        write_u32(header::DLL_STATE, state.to_u32());
        write_u32(header::DLL_DRAWN, drawn);
        if drawn > 0 {
            write_u32(header::DRAWN_TAG, render::tag(image));
        }
    }
}

impl ImguiRenderLoop for Overlay {
    fn initialize<'a>(&'a mut self, ctx: &mut Context, _render_context: &'a mut dyn RenderContext) {
        ctx.set_ini_filename(None);
        ctx.set_log_filename(None);
        let io = ctx.io_mut();
        io.config_flags |=
            imgui::ConfigFlags::NO_MOUSE | imgui::ConfigFlags::NO_MOUSE_CURSOR_CHANGE;
        io.mouse_draw_cursor = false;
        self.fonts.start(ctx);
    }

    fn before_render<'a>(&'a mut self, ctx: &mut Context, render: &'a mut dyn RenderContext) {
        self.fonts.renew(ctx, render);
    }

    fn render(&mut self, ui: &mut Ui) {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.frames = self.frames.wrapping_add(1);
            write_u32(header::DLL_BACKEND, self.backend.to_u32());
            let display = ui.io().display_size;
            write(header::DISPLAY, &display[0].to_le_bytes());
            write(header::DISPLAY + 4, &display[1].to_le_bytes());
            // Last, so that whoever sees a new frame knows its size.
            write_u32(header::DLL_FRAMES, self.frames);
            let control = read_u32(header::CONTROL);
            if control & p::CONTROL_EJECT != 0 {
                write(header::MAGIC, &[0; 8]);
                // Its code goes away with the module.
                self.mouse.follow(HINSTANCE(self.module as _), false);
                self.pointer.stop();
                self.blocker.stop();
                hudhook::eject();
                return;
            }
            self.blocks = self.wanted_blocks(control);
            self.sample_input(ui.io(), control);
            self.draw(ui);
        }));
        if result.is_err() {
            write_u32(header::DLL_STATE, DllState::Invalid.to_u32());
        }
    }

    fn before_wnd_proc(
        &self,
        _hwnd: HWND,
        umsg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> hudhook::BeforeWndProc {
        if read_u32(header::CONTROL) & p::CONTROL_SAMPLE_INPUT == 0 {
            return hudhook::BeforeWndProc::Continue;
        }
        match umsg {
            WM_INPUT => {
                let mut data = RAWINPUT::default();
                let mut size = size_of::<RAWINPUT>() as u32;
                // SAFETY: reading the message's own raw input data.
                let read = unsafe {
                    GetRawInputData(
                        HRAWINPUT(lparam.0 as _),
                        RID_INPUT,
                        Some((&mut data as *mut RAWINPUT).cast()),
                        &mut size,
                        size_of::<RAWINPUTHEADER>() as u32,
                    )
                };
                if read != u32::MAX && data.header.dwType == RIM_TYPEMOUSE.0 {
                    // SAFETY: the header says this is mouse data.
                    let mouse = unsafe { data.data.mouse };
                    // MOUSE_MOVE_ABSOLUTE (tablets, remote desktop) is not a delta.
                    if mouse.usFlags.0 & 1 == 0 {
                        RAW_DX.fetch_add(mouse.lLastX, Ordering::Relaxed);
                        RAW_DY.fetch_add(mouse.lLastY, Ordering::Relaxed);
                        RAW_SEEN.store(true, Ordering::Relaxed);
                    }
                }
            }
            WM_MOUSEWHEEL => {
                WHEEL.fetch_add((wparam.0 >> 16) as u16 as i16 as i32, Ordering::Relaxed);
            }
            WM_MOUSEHWHEEL => {
                HWHEEL.fetch_add((wparam.0 >> 16) as u16 as i16 as i32, Ordering::Relaxed);
            }
            _ => {}
        }
        hudhook::BeforeWndProc::Continue
    }

    fn message_filter(&self, _io: &Io) -> MessageFilter {
        let mut filter = MessageFilter::empty();
        if self.blocks & p::CONTROL_BLOCK_KEYBOARD != 0 {
            filter |= MessageFilter::InputKeyboard;
        }
        if self.blocks & p::CONTROL_BLOCK_MOUSE != 0 {
            filter |= MessageFilter::InputMouse | MessageFilter::InputRaw;
        }
        filter
    }
}

/// The window with the focus, if it's one of the game's.
fn front_window() -> Option<HWND> {
    let mut pid = 0;
    // SAFETY: plain calls with an out-parameter.
    let window = unsafe {
        let window = GetForegroundWindow();
        GetWindowThreadProcessId(window, Some(&mut pid));
        window
    };
    // SAFETY: a plain call.
    (pid == unsafe { GetCurrentProcessId() }).then_some(window)
}

/// Whether a key is down right now, whatever the game is told.
fn is_held(vk: u8) -> bool {
    // SAFETY: a plain call.
    let state = block::unblocked(|| unsafe { GetAsyncKeyState(vk.into()) });
    state as u16 & 0x8000 != 0
}

/// DLL names the game's own executable imports, read from its mapped image.
/// A header that doesn't make sense, or that something unmapped, gives none.
fn exe_imports() -> Vec<String> {
    // SAFETY: a plain lookup of the module the process started with.
    let Ok(module) = (unsafe { GetModuleHandleW(windows::core::PCWSTR::null()) }) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    let _ = read_imports(module.0 as u64, &mut names);
    names
}

/// Adds the names to `names` until one can't be read.
fn read_imports(base: u64, names: &mut Vec<String>) -> Option<()> {
    const DIRECTORY_SIZE: u64 = 20;
    let u16_at = |at: u64| {
        let mut b = [0; 2];
        read_game(base + at, &mut b).then(|| u16::from_le_bytes(b))
    };
    let u32_at = |at: u64| {
        let mut b = [0; 4];
        read_game(base + at, &mut b).then(|| u64::from(u32::from_le_bytes(b)))
    };
    if u16_at(0)? != 0x5a4d {
        return None;
    }
    let nt = u32_at(0x3c)?;
    let optional = nt + 24;
    if u32_at(nt)? != 0x4550 || u16_at(optional)? != 0x20b {
        return None;
    }
    let image_size = u32_at(optional + 56)?;
    let mut at = u32_at(optional + 120)?;
    while at != 0 && at + DIRECTORY_SIZE <= image_size && names.len() < 512 {
        let name = u32_at(at + 12)?;
        if name == 0 || name >= image_size {
            break;
        }
        let mut bytes = [0; 64];
        let held = bytes.len().min((image_size - name) as usize);
        if !read_game(base + name, &mut bytes[..held]) {
            return None;
        }
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        names.push(String::from_utf8_lossy(&bytes[..end]).to_ascii_lowercase());
        at += DIRECTORY_SIZE;
    }
    Some(())
}

/// The API the game renders with: what its executable imports (Proton loads
/// `d3d12.dll` into DX11 games too), else what is loaded.
fn backend() -> Backend {
    let imports = exe_imports();
    if imports.iter().any(|n| n == "d3d11.dll") {
        return Backend::Dx11;
    }
    if imports.iter().any(|n| n == "d3d12.dll") {
        return Backend::Dx12;
    }
    // SAFETY: plain lookups of already loaded modules.
    let loaded = |name: windows::core::PCWSTR| unsafe { GetModuleHandleW(name) }.is_ok();
    if loaded(w!("d3d11.dll")) || !loaded(w!("d3d12.dll")) {
        Backend::Dx11
    } else {
        Backend::Dx12
    }
}

fn start(module: HINSTANCE) {
    let backend = backend();
    write_u32(header::DLL_BACKEND, backend.to_u32());
    let builder = hudhook::Hudhook::builder().with_hmodule(module);
    let builder = match backend {
        Backend::Dx12 => {
            builder.with::<hudhook::hooks::dx12::ImguiDx12Hooks>(Overlay::new(backend, module))
        }
        _ => builder.with::<hudhook::hooks::dx11::ImguiDx11Hooks>(Overlay::new(backend, module)),
    };
    if builder.build().apply().is_err() {
        write(header::MAGIC, &[0; 8]);
        hudhook::eject();
    }
}

/// # Safety
/// Only for the loader to call, with the module's own handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllMain(
    module: HINSTANCE,
    reason: u32,
    _: *mut std::ffi::c_void,
) -> i32 {
    if reason == DLL_PROCESS_ATTACH {
        init_header();
        let raw = module.0 as usize;
        // Hooks are installed off the loader lock.
        std::thread::spawn(move || {
            let _ = std::panic::catch_unwind(|| start(HINSTANCE(raw as _)));
        });
    }
    1
}
