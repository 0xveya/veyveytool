use crate::math::*;
use crate::protocol::{self as p, header};
use crate::render::{self, Invalid};
use crate::*;
use std::cell::RefCell;

/// A fake game process holding one overlay buffer at `BASE`.
struct Memory(RefCell<Vec<u8>>);
const BASE: u64 = 0x7ff0_0000;

impl Memory {
    fn new() -> Self {
        let mut buf = vec![0u8; p::BUFFER_SIZE];
        buf[..p::HEADER_SIZE].copy_from_slice(&p::header_image(p::DEFAULT_SLOT_SIZE));
        Self(RefCell::new(buf))
    }
    fn local(&self, offset: usize, out: &mut [u8]) {
        let b = self.0.borrow();
        out.copy_from_slice(&b[offset..offset + out.len()]);
    }
}

impl RemoteMemory for Memory {
    fn read(&self, address: u64, buf: &mut [u8]) -> std::io::Result<()> {
        let at = address
            .checked_sub(BASE)
            .ok_or(std::io::ErrorKind::InvalidInput)? as usize;
        self.local(at, buf);
        Ok(())
    }
    fn write(&self, address: u64, bytes: &[u8]) -> std::io::Result<()> {
        let at = (address - BASE) as usize;
        self.0.borrow_mut()[at..at + bytes.len()].copy_from_slice(bytes);
        Ok(())
    }
}

#[derive(Default)]
struct Recorder {
    calls: Vec<String>,
    lines: Vec<(Vec2, Vec2)>,
}

impl Painter for Recorder {
    fn line(&mut self, a: Vec2, b: Vec2, _: Color, _: f32) {
        self.lines.push((a, b));
        self.calls.push("line".into());
    }
    fn polyline(&mut self, points: &[Vec2], _: Color, _: f32, closed: bool) {
        self.calls
            .push(format!("polyline {} {closed}", points.len()));
    }
    fn fill_convex(&mut self, points: &[Vec2], _: Color) {
        self.calls.push(format!("fill {}", points.len()));
    }
    fn circle(&mut self, c: Vec2, r: f32, _: Color, _: f32, _: u32, filled: bool) {
        self.calls
            .push(format!("circle {:.0},{:.0} {r} {filled}", c[0], c[1]));
    }
    fn rect(&mut self, _: Vec2, _: Vec2, _: Color, _: f32, _: f32, filled: bool) {
        self.calls.push(format!("rect {filled}"));
    }
    fn text(&mut self, at: Vec2, _: Color, _: f32, text: &str, _: bool) {
        self.calls
            .push(format!("text {:.0},{:.0} {text}", at[0], at[1]));
    }
}

fn approx(a: Vec2, b: Vec2) -> bool {
    (a[0] - b[0]).abs() < 1e-2 && (a[1] - b[1]).abs() < 1e-2
}

/// Camera at the origin looking down +Z with +Y up (FromSoft-style basis).
fn camera() -> Camera {
    Camera {
        position: [0., 0., 0.],
        right: [1., 0., 0.],
        up: [0., 1., 0.],
        forward: [0., 0., 1.],
        fov_y: std::f32::consts::FRAC_PI_2,
        aspect: 16. / 9.,
        near: 0.1,
        far: 1000.,
    }
}

const VIEWPORT: Vec2 = [1920., 1080.];

#[test]
fn points_project_to_pixels_and_behind_is_hidden() {
    let m = camera().view_proj();
    assert!(approx(
        project_point(&m, [0., 0., 10.], VIEWPORT).unwrap(),
        [960., 540.]
    ));
    // fov 90°: y = z sits on the top edge; x = z·aspect on the right edge.
    assert!(approx(
        project_point(&m, [0., 10., 10.], VIEWPORT).unwrap(),
        [960., 0.]
    ));
    assert!(approx(
        project_point(&m, [10. * 16. / 9., 0., 10.], VIEWPORT).unwrap(),
        [1920., 540.]
    ));
    assert_eq!(project_point(&m, [0., 0., -5.], VIEWPORT), None);
    // Between the eye and the near plane.
    assert_eq!(project_point(&m, [0., 0., 0.05], VIEWPORT), None);
}

#[test]
fn matches_the_elden_ring_camera_formula() {
    // view: x=dot(W-C,R), y=dot(W-C,U), z=dot(W-C,F); ndc=(x·k/(a·z), y·k/z), k=1/tan(fov/2)
    let (r, u, f, c) = (
        [0.8f32, 0., -0.6],
        [0., 1., 0.],
        [0.6, 0., 0.8],
        [100., 20., -50.],
    );
    let (fov, aspect) = (0.9f32, 1.6f32);
    let rows = [
        [r[0], r[1], r[2], 0.],
        [u[0], u[1], u[2], 0.],
        [f[0], f[1], f[2], 0.],
        [c[0], c[1], c[2], 1.],
    ];
    let m = Camera::from_fromsoft(rows, fov, aspect, 0.1, 10000.).view_proj();
    let w = [104., 21.5, -40.];
    let d = sub(w, c);
    let (x, y, z) = (dot(d, r), dot(d, u), dot(d, f));
    let k = 1. / (fov / 2.).tan();
    let ndc = [x * k / (aspect * z), y * k / z];
    let expect = [
        (ndc[0] + 1.) * 0.5 * VIEWPORT[0],
        (1. - ndc[1]) * 0.5 * VIEWPORT[1],
    ];
    assert!(approx(project_point(&m, w, VIEWPORT).unwrap(), expect));
}

#[test]
fn quaternion_camera_looks_down_negative_z() {
    let cam = Camera::from_rotation_rh([0., 0., 0.], [0., 0., 0., 1.], 1., 1., 0.1, f32::INFINITY);
    assert!(cam.is_valid());
    let m = cam.view_proj();
    assert!(approx(
        project_point(&m, [0., 0., -3.], [100., 100.]).unwrap(),
        [50., 50.]
    ));
    assert_eq!(project_point(&m, [0., 0., 3.], [100., 100.]), None);
}

#[test]
fn segments_are_clipped_at_the_near_plane() {
    let m = camera().view_proj();
    // Fully in front: unchanged.
    let (a, b) = project_segment(&m, [-1., 0., 5.], [1., 0., 5.], VIEWPORT).unwrap();
    assert!(a[0] < 960. && b[0] > 960.);
    // Crossing from behind: the far end survives, the near end lands on the near plane.
    let (a, b) = project_segment(&m, [0.1, 0., -5.], [0.1, 0., 5.], VIEWPORT).unwrap();
    assert!(
        a[0].is_finite() && a[0] > b[0],
        "near end is pushed outwards: {a:?} {b:?}"
    );
    assert!(approx(
        b,
        project_point(&m, [0.1, 0., 5.], VIEWPORT).unwrap()
    ));
    // Fully behind.
    assert_eq!(
        project_segment(&m, [0., 0., -1.], [0., 1., -2.], VIEWPORT),
        None
    );
}

#[test]
fn polylines_split_where_they_pass_behind_the_camera() {
    let m = camera().view_proj();
    let pts = [
        [-1., 0., 5.],
        [1., 0., 5.],
        [1., 0., -5.],
        [-1., 0., -5.],
        [-1., 0., 5.],
        [0., 1., 6.],
    ];
    let runs = project_polyline(&m, &pts, false, VIEWPORT);
    assert_eq!(runs.len(), 2, "{runs:?}");
    // A closed square fully in front is one closed run of 5 points.
    let square = [[-1., -1., 5.], [1., -1., 5.], [1., 1., 5.], [-1., 1., 5.]];
    let runs = project_polyline(&m, &square, true, VIEWPORT);
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].len(), 5);
}

#[test]
fn frames_publish_and_render_through_the_buffer() {
    let memory = Memory::new();
    let mut overlay = Overlay::connect(&memory, BASE).unwrap();
    let mut frame = Frame::new();
    frame.set_camera(&camera());
    frame
        .text([10., 10.], "veyveytool", Color::WHITE, 18.)
        .text_with([100., 40.], "four", Color::WHITE, 10., p::RIGHT | p::PLAIN)
        .line([0., 0.], [100., 100.], Color::RED, 2.)
        .fill_rect([5., 5.], [50., 50.], Color::BLACK.with_alpha(128), 4.)
        .circle([200., 200.], 20., Color::GREEN, 2.)
        .point_3d([0., 0., 10.], Color::YELLOW, 6.)
        .text_3d([0., 0., 10.], "here", Color::YELLOW, 16.)
        .aabb([-1., -1., 4.], [1., 1., 6.], Color::CYAN, 1.)
        .sphere([0., 0., 20.], 2., Color::MAGENTA, 1.)
        .polyline_3d(
            &[[-1., 0., 5.], [1., 0., 5.], [1., 0., -5.]],
            Color::BLUE,
            1.,
            false,
        );
    overlay.publish(&frame).unwrap();

    let mut reader = Reader::new();
    assert_eq!(reader.poll(|o, b| memory.local(o, b)), Poll::Updated);
    assert_eq!(reader.poll(|o, b| memory.local(o, b)), Poll::Unchanged);
    let image = reader.frame().unwrap();
    let Projection::Matrix(m) = render::projection(image).unwrap() else {
        panic!()
    };
    let mut painter = Recorder::default();
    let drawn = render::render(image, Some(&m), VIEWPORT, &mut painter).unwrap();
    assert_eq!(drawn, 10);
    assert!(
        painter.calls.contains(&"circle 960,540 6 true".to_string()),
        "{:?}",
        painter.calls
    );
    assert!(painter.calls.contains(&"text 10,10 veyveytool".to_string()));
    assert!(painter.calls.contains(&"text 80,40 four".to_string()));
    // 12 box edges + 1 line; sphere rings and the clipped polyline are polylines.
    assert_eq!(painter.lines.len(), 13);
    assert_eq!(
        painter
            .calls
            .iter()
            .filter(|c| c.starts_with("polyline"))
            .count(),
        4
    );

    // Without a camera, world primitives are skipped but screen ones drawn.
    let mut painter = Recorder::default();
    assert_eq!(
        render::render(image, None, VIEWPORT, &mut painter).unwrap(),
        5
    );

    // A second publish goes to the other slot and is picked up.
    let mut second = Frame::new();
    second.text([0., 0.], "two", Color::WHITE, 12.);
    overlay.publish(&second).unwrap();
    assert_eq!(reader.poll(|o, b| memory.local(o, b)), Poll::Updated);
    assert_eq!(reader.key().unwrap().0, 1);
    overlay.clear().unwrap();
    assert_eq!(reader.poll(|o, b| memory.local(o, b)), Poll::Empty);
    assert!(reader.frame().is_none());
}

#[test]
fn a_frame_returns_after_the_header_was_gone() {
    let memory = Memory::new();
    let mut overlay = Overlay::connect(&memory, BASE).unwrap();
    let mut frame = Frame::new();
    frame.text([0., 0.], "still here", Color::WHITE, 12.);
    overlay.publish(&frame).unwrap();
    let mut reader = Reader::new();
    assert_eq!(reader.poll(|o, b| memory.local(o, b)), Poll::Updated);
    assert_eq!(reader.poll(|_, b| b.fill(0)), Poll::NoHeader);
    assert!(reader.frame().is_none());
    assert_eq!(reader.poll(|o, b| memory.local(o, b)), Poll::Updated);
    assert!(reader.frame().is_some());
}

#[test]
fn half_written_slots_keep_the_previous_frame() {
    let memory = Memory::new();
    let mut overlay = Overlay::connect(&memory, BASE).unwrap();
    let mut frame = Frame::new();
    frame.text([0., 0.], "first", Color::WHITE, 12.);
    overlay.publish(&frame).unwrap();
    let mut reader = Reader::new();
    assert_eq!(reader.poll(|o, b| memory.local(o, b)), Poll::Updated);
    let first = (reader.frame().unwrap().to_vec(), reader.key());
    // The app died halfway through the next frame: sequence odd, active moved.
    let slot1 = p::SLOTS_OFFSET + p::DEFAULT_SLOT_SIZE;
    memory
        .write(BASE + slot1 as u64, &1u32.to_le_bytes())
        .unwrap();
    memory
        .write(BASE + header::ACTIVE as u64, &1u32.to_le_bytes())
        .unwrap();
    assert_eq!(reader.poll(|o, b| memory.local(o, b)), Poll::Torn);
    assert_eq!(reader.frame(), Some(&*first.0));
    // A sequence that changes during the copy is torn too.
    memory
        .write(BASE + slot1 as u64, &2u32.to_le_bytes())
        .unwrap();
    let mut calls = 0;
    let poll = reader.poll(|o, b| {
        memory.local(o, b);
        if o == slot1 && b.len() == 4 {
            calls += 1;
            if calls == 2 {
                b.copy_from_slice(&3u32.to_le_bytes());
            }
        }
    });
    assert_eq!(poll, Poll::Torn);
    assert_eq!(calls, 2);
    assert_eq!(
        reader.frame(),
        Some(&*first.0),
        "the old frame is still drawn"
    );
    assert_eq!(reader.key(), first.1);
    // A reconnecting app continues from the stored sequences.
    let mut again = Overlay::connect(&memory, BASE).unwrap();
    again.publish(&frame).unwrap();
    assert_eq!(reader.poll(|o, b| memory.local(o, b)), Poll::Updated);
}

#[test]
fn malformed_frames_draw_nothing() {
    let mut frame = Frame::new();
    frame
        .text([0., 0.], "ok", Color::WHITE, 12.)
        .line([0., 0.], [1., 1.], Color::RED, 1.);
    let good = frame.encode();
    assert_eq!(render::validate(&good), Ok(2));

    let mut bad = good.clone();
    bad[p::slot::COUNT] = 3;
    assert_eq!(render::validate(&bad), Err(Invalid::Count));
    let mut bad = good.clone();
    bad[p::slot::LEN..p::slot::LEN + 4].copy_from_slice(&(1u32 << 30).to_le_bytes());
    assert_eq!(render::validate(&bad), Err(Invalid::Length));
    let mut bad = good.clone();
    bad[p::SLOT_HEADER_SIZE] = 99;
    assert_eq!(render::validate(&bad), Err(Invalid::Kind(99)));
    let mut bad = good.clone();
    // Text length past its record.
    bad[p::SLOT_HEADER_SIZE + 24] = 200;
    assert_eq!(render::validate(&bad), Err(Invalid::Record));
    let mut bad = good.clone();
    bad[p::slot::CAMERA] = 7;
    assert_eq!(render::validate(&bad), Err(Invalid::Camera));
    let mut painter = Recorder::default();
    assert!(render::render(&bad, None, VIEWPORT, &mut painter).is_err());
    assert!(painter.calls.is_empty());
    // Every truncation of a valid image is rejected, never a panic.
    for len in 0..good.len() {
        let mut cut = good[..len].to_vec();
        if cut.len() >= p::SLOT_HEADER_SIZE {
            let body = (len - p::SLOT_HEADER_SIZE) as u32;
            cut[p::slot::LEN..p::slot::LEN + 4].copy_from_slice(&body.to_le_bytes());
        }
        let _ = render::validate(&cut);
    }
    // Non-finite coordinates are skipped individually.
    let mut frame = Frame::new();
    frame.line([f32::NAN, 0.], [1., 1.], Color::RED, 1.).line(
        [0., 0.],
        [1., 1.],
        Color::RED,
        f32::INFINITY,
    );
    let mut painter = Recorder::default();
    assert_eq!(
        render::render(&frame.encode(), None, VIEWPORT, &mut painter),
        Ok(1)
    );
}

#[test]
fn reader_rejects_missing_or_foreign_headers() {
    let memory = Memory::new();
    memory.write(BASE, &0u64.to_le_bytes()).unwrap();
    let mut reader = Reader::new();
    assert_eq!(reader.poll(|o, b| memory.local(o, b)), Poll::NoHeader);
    assert!(Overlay::connect(&memory, BASE).is_err());
    let memory = Memory::new();
    memory
        .write(BASE + header::VERSION as u64, &99u32.to_le_bytes())
        .unwrap();
    assert!(Overlay::connect(&memory, BASE).is_err());
}

#[test]
fn long_polylines_and_text_are_split_and_truncated() {
    let mut frame = Frame::new();
    let pts: Vec<Vec3> = (0..20_000).map(|i| [i as f32, 0., 10.]).collect();
    frame.polyline_3d(&pts, Color::WHITE, 1., true);
    assert!(frame.len() > 3);
    frame.text([0., 0.], &"é".repeat(2000), Color::WHITE, 12.);
    assert!(render::validate(&frame.encode()).is_ok());
    let flat: Vec<Vec2> = (0..20_000).map(|i| [i as f32, 0.]).collect();
    let mut frame = Frame::new();
    frame.polyline(&flat, Color::WHITE, 1., false);
    assert!(render::validate(&frame.encode()).is_ok());
}

#[test]
fn frames_too_large_for_the_slot_are_refused() {
    let memory = Memory::new();
    let mut overlay = Overlay::connect(&memory, BASE).unwrap();
    let mut frame = Frame::new();
    for i in 0..10_000 {
        frame.line_3d([i as f32, 0., 0.], [0., 0., 0.], Color::WHITE, 1.);
    }
    assert!(frame.encoded_len() > overlay.capacity());
    assert!(overlay.publish(&frame).is_err());
}

#[test]
fn remote_camera_round_trips_and_resolves_its_chain() {
    let remote = RemoteCamera {
        base: 0x1_4000_0000 + 0x03D6_99E8,
        offsets: [0x08, 0, 0, 0],
        offset_count: 2,
        matrix_offset: 0x10,
        fov_offset: Some(0x50),
        fov_in_degrees: false,
        fov: 1.,
        near: 0.1,
        far: f32::INFINITY,
    };
    let mut frame = Frame::new();
    frame.projection = Projection::Remote(remote);
    frame.point_3d([0., 0., 5.], Color::RED, 4.);
    let image = frame.encode();
    assert_eq!(
        render::projection(&image).unwrap(),
        Projection::Remote(remote)
    );
    // base → 0x1000 (+8) → 0x2000 (+0) = camera struct.
    let resolved = remote.resolve(|a| match a {
        a if a == remote.base => Some(0x1000),
        0x1008 => Some(0x2000),
        _ => None,
    });
    assert_eq!(resolved, Some(0x2000));
    assert_eq!(remote.resolve(|_| Some(0)), None);
    let rows = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ];
    let m = remote
        .view_proj(rows, Some(std::f32::consts::FRAC_PI_2), 1.)
        .unwrap();
    assert!(approx(
        project_point(&m, [0., 0., 5.], [100., 100.]).unwrap(),
        [50., 50.]
    ));
    assert_eq!(remote.view_proj(rows, Some(f32::NAN), 1.), None);
    assert_eq!(remote.view_proj(rows, None, 1.), None);
}

#[test]
fn input_blocks_round_trip_and_tear_safely() {
    let memory = Memory::new();
    let overlay = Overlay::connect(&memory, BASE).unwrap();
    assert_eq!(overlay.input().unwrap(), None, "nothing written yet");
    let mut state = InputState {
        frame: 42,
        qpc: 1_000_000,
        qpc_frequency: 10_000_000,
        flags: p::INPUT_FOREGROUND | p::INPUT_SAMPLED,
        mouse_buttons: 0b101,
        mouse_delta: [-3, 7],
        wheel: [1., 0.],
        pad: Some(Pad {
            index: 1,
            buttons: 0x1000,
            left_trigger: 10,
            right_trigger: 255,
            left_stick: [-32768, 32767],
            right_stick: [5, -5],
        }),
        cursor: [12.5, 40.],
        ..Default::default()
    };
    state.set_key(0x57, true); // W
    state.set_key(0x10, true); // Shift
    let mut seq = 0;
    let at = BASE + p::INPUT_OFFSET as u64;
    input::write_input(&mut seq, &state, |o, b| {
        memory.write(at + o as u64, b).unwrap()
    });
    let read = overlay.input().unwrap().unwrap();
    assert_eq!(
        read,
        InputState {
            flags: state.flags | p::INPUT_PAD,
            ..state
        }
    );
    assert!(read.key(0x57) && read.key(0x10) && !read.key(0x41));
    assert!(read.foreground() && read.sampled());
    // While the DLL writes (sequence odd) the reader gives up rather than tear.
    memory.write(at, &(seq + 1).to_le_bytes()).unwrap();
    assert_eq!(overlay.input().unwrap(), None);
    let later = InputState {
        qpc: 1_100_000,
        ..state
    };
    assert_eq!(later.seconds_since(&state), Some(0.01));
}

#[test]
fn control_flags_are_written_to_the_header() {
    let memory = Memory::new();
    let mut overlay = Overlay::connect(&memory, BASE).unwrap();
    overlay
        .update_control(p::CONTROL_BLOCK_MOUSE | p::CONTROL_SAMPLE_INPUT, true)
        .unwrap();
    overlay
        .update_control(p::CONTROL_BLOCK_KEYBOARD, true)
        .unwrap();
    overlay
        .update_control(p::CONTROL_BLOCK_MOUSE, false)
        .unwrap();
    let status = overlay.status().unwrap();
    assert_eq!(
        status.control,
        p::CONTROL_BLOCK_KEYBOARD | p::CONTROL_SAMPLE_INPUT
    );
    assert_eq!(status.state, p::DllState::Idle);
    assert_eq!(
        Overlay::connect(&memory, BASE).unwrap().control(),
        status.control
    );
}

#[test]
fn typed_characters_come_once_and_in_order() {
    let mut typed = publish::Typed::default();
    let mut enter = |text: &str| {
        for c in text.chars() {
            typed.last[typed.count as usize % p::TYPED_KEPT] = c.into();
            typed.count += 1;
        }
        typed
    };
    assert_eq!(enter("käse").since(0), "käse");
    assert_eq!(enter(" und brot").since(4), " und brot");
    assert_eq!(enter("").since(13), "");
    // Only the last ones are kept.
    assert_eq!(enter("abcdefghijklmnopqrst").since(13), "efghijklmnopqrst");
}
