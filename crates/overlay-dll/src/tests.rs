//! The DLL's side of the buffer, without a game: the app connects to this
//! process and Dear ImGui builds the draw lists without a renderer.
use super::*;
use hudhook::windows::Win32::UI::WindowsAndMessaging::WM_KEYDOWN;
use std::io::Result;
use std::sync::{Mutex, MutexGuard, PoisonError};
use veyveytool_overlay::{Frame, Overlay as App, RemoteCamera, RemoteMemory};

/// This process as the app sees a game.
struct ThisProcess;

impl RemoteMemory for ThisProcess {
    fn read(&self, address: u64, buf: &mut [u8]) -> Result<()> {
        read((address - base() as u64) as usize, buf);
        Ok(())
    }
    fn write(&self, address: u64, bytes: &[u8]) -> Result<()> {
        write((address - base() as u64) as usize, bytes);
        Ok(())
    }
}

/// The buffer as a new DLL leaves it, one test at a time.
fn fresh() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    write(0, &[0; p::BUFFER_SIZE]);
    init_header();
    for wheel in [&WHEEL, &HWHEEL, &RAW_DX, &RAW_DY] {
        wheel.store(0, Ordering::Relaxed);
    }
    turn
}

fn connect() -> App<ThisProcess> {
    App::connect(ThisProcess, base() as u64).unwrap()
}

/// A game window of 800x600 that presents.
struct Game {
    context: Context,
    overlay: Overlay,
}

impl Game {
    fn new() -> Self {
        let mut context = Context::create();
        context.set_ini_filename(None);
        context.io_mut().display_size = [800., 600.];
        context
            .fonts()
            .add_font(&[imgui::FontSource::DefaultFontData { config: None }]);
        context.fonts().build_rgba32_texture();
        let overlay = Overlay::new(Backend::Dx12, HINSTANCE::default());
        Self { context, overlay }
    }

    /// Presents once. How many vertices ended up on the screen.
    fn present(&mut self) -> usize {
        self.context.io_mut().delta_time = 1. / 60.;
        self.overlay.render(self.context.new_frame());
        self.context.render().total_vtx_count as usize
    }
}

#[test]
fn a_published_frame_is_drawn_until_it_is_cleared() {
    let _turn = fresh();
    let (mut app, mut game) = (connect(), Game::new());
    assert_eq!(game.present(), 0);
    assert_eq!(app.status().unwrap().state, DllState::Idle);

    let mut frame = Frame::new();
    frame.tag = 71;
    frame
        .line([10., 10.], [100., 50.], Color(!0), 2.)
        .fill_circle([200., 200.], 20., Color(!0))
        .text([300., 300.], "Asylum Demon", Color(!0), 20.);
    app.publish(&frame).unwrap();
    let drawn = game.present();
    // The text alone has a shadow and four corners a letter.
    assert!(drawn > 2 * 4 * 11, "{drawn}");
    let status = app.status().unwrap();
    assert_eq!((status.state, status.drawn), (DllState::Drawing, 3));
    assert_eq!((status.backend, status.frames), (Backend::Dx12, 2));
    assert_eq!(status.display, [800., 600.]);
    assert_eq!(status.drawn_tag, 71);

    app.clear().unwrap();
    assert_eq!(game.present(), 0);
    assert_eq!(app.status().unwrap().drawn, 0);
}

#[test]
fn a_frame_of_an_app_that_closed_disappears() {
    let _turn = fresh();
    let (mut app, mut game) = (connect(), Game::new());
    let mut frame = Frame::new();
    frame.fill_rect([0., 0.], [50., 50.], Color(!0), 0.);
    frame.ttl_ms = 30;
    app.publish(&frame).unwrap();
    assert!(game.present() > 0);
    std::thread::sleep(Duration::from_millis(40));
    assert_eq!(game.present(), 0);
    assert_eq!(app.status().unwrap().state, DllState::Expired);
    app.publish(&frame).unwrap();
    assert!(game.present() > 0, "a new one shows again");
}

#[test]
fn garbage_in_the_buffer_draws_nothing() {
    let _turn = fresh();
    let (mut app, mut game) = (connect(), Game::new());
    let mut frame = Frame::new();
    frame.line([0., 0.], [9., 9.], Color(!0), 1.);
    app.publish(&frame).unwrap();
    write_u32(header::SLOT_SIZE, u32::MAX);
    assert_eq!(game.present(), 0);
    write(0, &[0xff; p::BUFFER_SIZE]);
    write_u32(header::CONTROL, 0);
    assert_eq!(game.present(), 0);

    write(p::BUFFER_SIZE - 2, &[7; 4]);
    let mut past = [1; 4];
    read(p::BUFFER_SIZE - 2, &mut past);
    assert_eq!(past, [7, 7, 0, 0], "nothing past the end");
}

#[test]
fn the_wheel_is_counted_between_two_presents() {
    let _turn = fresh();
    let (mut app, mut game) = (connect(), Game::new());
    app.set_control(p::CONTROL_SAMPLE_INPUT).unwrap();
    let scroll = |game: &Game, message, notches: i32| {
        let units = WPARAM(((notches * 120) as u32 as usize) << 16);
        let hwnd = HWND::default();
        (game.overlay).before_wnd_proc(hwnd, message, units, LPARAM(0));
    };
    scroll(&game, WM_MOUSEWHEEL, -2);
    scroll(&game, WM_MOUSEWHEEL, -1);
    scroll(&game, WM_MOUSEHWHEEL, 1);
    scroll(&game, WM_KEYDOWN, 5);
    game.present();
    let input = app.input().unwrap().unwrap();
    assert_eq!(input.wheel, [-3., 1.]);
    assert!(input.flags & p::INPUT_SAMPLED != 0 && input.frame == 1);
    game.present();
    assert_eq!(app.input().unwrap().unwrap().wheel, [0., 0.]);
}

/// The window messages the game doesn't get after its next present.
fn filter_of(game: &mut Game) -> u32 {
    game.present();
    let overlay = &game.overlay;
    overlay.message_filter(game.context.io_mut()).bits()
}

#[test]
fn the_game_keeps_its_input_unless_the_app_blocks_it() {
    let _turn = fresh();
    let (mut app, mut game) = (connect(), Game::new());
    let mut filter = |control| {
        app.set_control(control).unwrap();
        app.beat().unwrap();
        filter_of(&mut game)
    };
    let mouse = MessageFilter::InputMouse | MessageFilter::InputRaw;
    assert_eq!(filter(0), 0);
    let keyboard = MessageFilter::InputKeyboard;
    assert_eq!(filter(p::CONTROL_BLOCK_KEYBOARD), keyboard.bits());
    assert_eq!(filter(p::CONTROL_BLOCK_MOUSE), mouse.bits());
}

#[test]
fn the_game_gets_its_input_back_when_the_app_is_gone() {
    let _turn = fresh();
    let (mut app, mut game) = (connect(), Game::new());
    app.set_control(p::CONTROL_BLOCK_KEYBOARD).unwrap();
    app.beat().unwrap();
    assert_ne!(filter_of(&mut game), 0);
    game.overlay.beat.1 -= Duration::from_millis(p::BEAT_MS);
    assert_eq!(filter_of(&mut game), 0);
    // It only hung.
    app.beat().unwrap();
    assert_ne!(filter_of(&mut game), 0);
}

#[test]
fn the_camera_is_followed_through_the_game_s_pointers() {
    #[repr(C)]
    struct Camera {
        rows: [[f32; 4]; 4],
        fov: f32,
    }
    let mut camera = Box::new(Camera {
        rows: Mat4::IDENTITY.0,
        fov: 1.,
    });
    let holder = [0u64, &raw const *camera as u64];
    let pointer = holder.as_ptr() as u64;
    let remote = RemoteCamera {
        base: &raw const pointer as u64,
        offsets: [8, 0, 0, 0],
        offset_count: 2,
        matrix_offset: 0,
        fov_offset: Some(64),
        fov_in_degrees: false,
        fov: 0.,
        near: 0.1,
        far: 100.,
    };
    let view = |remote| Overlay::view_proj(Projection::Remote(remote), [800., 600.]);
    let near = view(remote).expect("a camera");
    camera.fov = 0.5;
    std::hint::black_box(&mut camera);
    assert_ne!(view(remote).unwrap().0, near.0, "read again every time");
    let gone = RemoteCamera { base: 0, ..remote };
    assert!(view(gone).is_none());
    let unmapped = RemoteCamera { base: 8, ..remote };
    assert!(view(unmapped).is_none());
    assert!(Overlay::view_proj(Projection::None, [800., 600.]).is_none());
}

/// An executable that imports `names`, as the loader maps it.
fn image(names: &[&str]) -> Vec<u8> {
    let mut image = vec![0u8; 0x1000];
    let mut put = |at: usize, bytes: &[u8]| image[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, b"MZ");
    put(0x3c, &0x80u32.to_le_bytes());
    put(0x80, b"PE\0\0");
    put(0x98, &0x20bu16.to_le_bytes());
    put(0x98 + 56, &0x1000u32.to_le_bytes());
    put(0x98 + 120, &0x200u32.to_le_bytes());
    for (i, name) in names.iter().enumerate() {
        let at = 0x800 + 0x40 * i;
        put(0x200 + 20 * i + 12, &(at as u32).to_le_bytes());
        put(at, name.as_bytes());
    }
    image
}

#[test]
fn imports_are_read_from_the_mapped_executable() {
    let own = exe_imports();
    assert!(own.iter().any(|name| name == "kernel32.dll"), "{own:?}");

    let imports = |image: &[u8]| {
        let mut names = Vec::new();
        let _ = read_imports(image.as_ptr() as u64, &mut names);
        names
    };
    let good = image(&["KERNEL32.dll", "d3d11.dll"]);
    assert_eq!(imports(&good), ["kernel32.dll", "d3d11.dll"]);
    let mut changed = good.clone();
    changed[0x98] = 0;
    assert!(imports(&changed).is_empty(), "not 64-bit");
    let mut changed = good.clone();
    changed[0x3c..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(imports(&changed).is_empty(), "headers nowhere");
    let mut changed = good;
    changed[0x200 + 20 + 12..][..4].copy_from_slice(&0x2000u32.to_le_bytes());
    assert_eq!(imports(&changed), ["kernel32.dll"], "a name past the end");
}

#[test]
fn only_what_is_typed_while_it_listens_counts() {
    let held = |keys: &[u8]| {
        let mut state = InputState::default();
        keys.iter().for_each(|key| state.set_key(*key, true));
        state
    };
    // SAFETY: a plain call.
    let window = Some(unsafe { windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow() });
    let mut typing = typing::Typing::default();
    let key_5 = 0x35;
    assert_eq!(typing.look(&held(&[key_5]), window), "", "held before");
    assert_eq!(typing.look(&held(&[]), window), "");
    assert_eq!(typing.look(&held(&[key_5]), window), "5");
    assert_eq!(typing.look(&held(&[key_5]), window), "", "still held");
    typing.look(&held(&[]), window);
    assert_eq!(typing.look(&held(&[0x11, key_5]), window), "", "a shortcut");
    typing.look(&held(&[]), window);
    assert_eq!(typing.look(&held(&[0x0d]), window), "", "types nothing");
    typing.look(&held(&[]), None);
    assert_eq!(typing.look(&held(&[key_5]), window), "");
}
