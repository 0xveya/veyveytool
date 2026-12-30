use super::*;

#[test]
fn wheels_scroll_as_far_as_windows_says() {
    assert_eq!(distance(120, 3, 500.), WHEEL_STEP);
    assert_eq!(distance(-60, 3, 500.), -WHEEL_STEP / 2.);
    assert_eq!(distance(120, 6, 500.), WHEEL_STEP * 2.);
    assert_eq!(distance(120, u32::MAX, 500.), 500.);
}

#[test]
fn only_some_keys_have_a_name() {
    let key = |key| keystroke(key).map(|keystroke| keystroke.key);
    assert_eq!(key(sys::VK_TAB), Some("tab"));
    assert_eq!(key(sys::VK_RETURN), Some("enter"));
    assert_eq!(key(b'A'.into()), Some(""));
    assert_eq!(key(sys::VK_SHIFT), None);
}

#[test]
fn places_have_two_signed_halves() {
    assert_eq!(pair(0x0002_FFFF), (-1, 2));
}

#[test]
fn only_what_changed_is_taken_over() {
    let mut shown = Shown {
        width: 4,
        height: 3,
        pixels: vec![0; 12],
    };
    let mut canvas = Canvas::new(4, 3);
    canvas.pixels.fill(7);
    let area = shown.clamped(Area::new(1.5, 1., 2.5, 9.));
    assert_eq!((area.left, area.top), (1, 1));
    assert_eq!((area.right, area.bottom), (3, 3));
    shown.update(&canvas, area);
    assert_eq!(shown.pixels, [0, 0, 0, 0, 0, 7, 7, 0, 0, 7, 7, 0]);
}

#[test]
fn a_window_that_never_showed_can_be_closed() {
    let options = Options {
        title: "veyveytool".into(),
        app_id: String::new(),
        size: (440., 540.),
        least: Some((440., 540.)),
    };
    let waker = Waker::default();
    let native = Native::open(&options, waker.clone()).unwrap();
    let scale = native.scale();
    let expected = [440., 540.].map(|side: f32| (side * scale).round() as usize);
    assert_eq!(native.size(), expected.into());
    assert!(matches!(native.next_event(), Some(Event::ReduceMotion(_))));
    waker.wake();
    let steps = Cell::new(0);
    native.run(|| {
        steps.set(steps.get() + 1);
        Next::Quit
    });
    assert_eq!(steps.get(), 1);
    drop(native);
    waker.wake();
}
