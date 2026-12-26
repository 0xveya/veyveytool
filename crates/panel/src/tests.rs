use super::*;
use veyveytool_overlay::{Color, Frame, InputState, Pad, Painter, Vec2, protocol as p, render};

const HD: [f32; 2] = [1920., 1080.];

fn item(label: &str, action: Option<u32>) -> Row<u32> {
    Row::Item {
        label: label.to_owned(),
        value: String::new(),
        is_current: false,
        action,
    }
}

fn button(label: &str, action: u32) -> Button<u32> {
    Button {
        label: label.to_owned(),
        action,
    }
}

fn pages() -> Vec<Page<u32>> {
    let mut saves = Page {
        name: "Saves",
        rows: vec![item("Asylum", Some(10)), item("Gargoyles", Some(11))],
        buttons: vec![],
    };
    if let Row::Item { is_current, .. } = &mut saves.rows[1] {
        *is_current = true;
    }
    vec![
        Page {
            name: "Practice",
            rows: vec![
                Row::Title("Player".to_owned()),
                Row::Switch {
                    label: "No Death".to_owned(),
                    is_on: true,
                    action: 1,
                },
                item("only to read", None),
                item("Rest", Some(2)),
            ],
            buttons: vec![button("Undo", 3), button("Next", 4)],
        },
        saves,
    ]
}

fn press(panel: &mut Panel<u32>, presses: &[Press]) -> Vec<u32> {
    (presses.iter())
        .filter_map(|press| match panel.press(*press) {
            Outcome::Chose(action) => Some(action),
            _ => None,
        })
        .collect()
}

#[test]
fn arrows_go_over_what_can_be_chosen_and_around_the_ends() {
    use Press::*;
    let mut panel = Panel::new(pages());
    let all = [
        Accept, Down, Accept, Down, Accept, Right, Accept, Right, Accept,
    ];
    assert_eq!(press(&mut panel, &all), [1, 2, 3, 4, 4]);
    assert_eq!(press(&mut panel, &[Left, Accept, Down, Accept]), [3, 1]);
    assert_eq!(press(&mut panel, &[Up, Accept]), [3]);
    assert_eq!(panel.press(Back), Outcome::Close);
}

#[test]
fn left_and_right_go_from_heading_to_heading() {
    use Press::*;
    let mut pages = pages();
    let title = |text: &str| Row::Title(text.to_owned());
    pages[0].rows = vec![
        title("Player"),
        item("a", Some(1)),
        item("b", Some(2)),
        title("Game"),
        item("c", Some(3)),
        title("Empty"),
    ];
    let mut panel = Panel::new(pages);
    let all = [
        Down, Right, Accept, Right, Accept, Left, Accept, Left, Accept,
    ];
    assert_eq!(press(&mut panel, &all), [3, 1, 3, 1]);
    assert_eq!(panel.page(), Some("Practice"));
}

#[test]
fn a_page_starts_at_what_is_going_on() {
    use Press::*;
    let mut panel = Panel::new(pages());
    assert_eq!(press(&mut panel, &[Right, Accept]), [11]);
    assert_eq!(panel.page(), Some("Saves"));
    assert_eq!(press(&mut panel, &[PageAfter, Accept]), [1]);
    panel.show("Saves");
    assert_eq!(press(&mut panel, &[Up, Accept]), [10]);
}

#[test]
fn new_content_keeps_the_page_and_the_place() {
    use Press::*;
    let mut panel = Panel::new(pages());
    press(&mut panel, &[PageAfter, Up]);
    let mut changed = pages();
    changed.swap(0, 1);
    panel.update(changed);
    assert_eq!(press(&mut panel, &[Accept, Down]), [10]);
    // The focused row is gone: the one above it.
    let mut shorter = pages();
    shorter[1].rows.pop();
    panel.update(shorter);
    assert_eq!(press(&mut panel, &[Accept]), [10]);
    // The page is gone, too.
    panel.update(pages()[..1].to_vec());
    assert_eq!(panel.page(), Some("Practice"));
    panel.update(vec![]);
    assert_eq!(panel.press(Down), Outcome::Stay);
    assert_eq!(panel.press(Back), Outcome::Close);
    panel.draw(&mut Frame::new(), HD, &colors());
}

fn colors() -> draw::Colors {
    (&veyveytool_theme::Theme::default().palette()).into()
}

/// Everything that's drawn: areas and texts with where they start.
#[derive(Default)]
struct Drawn {
    areas: Vec<[Vec2; 2]>,
    texts: Vec<(String, Vec2)>,
}

impl Painter for Drawn {
    fn line(&mut self, _: Vec2, _: Vec2, _: Color, _: f32) {}
    fn polyline(&mut self, _: &[Vec2], _: Color, _: f32, _: bool) {}
    fn fill_convex(&mut self, _: &[Vec2], _: Color) {}
    fn circle(&mut self, _: Vec2, _: f32, _: Color, _: f32, _: u32, _: bool) {}
    fn rect(&mut self, min: Vec2, max: Vec2, _: Color, _: f32, _: f32, _: bool) {
        self.areas.push([min, max]);
    }
    fn text(&mut self, at: Vec2, _: Color, _: f32, text: &str, _: bool) {
        self.texts.push((text.to_owned(), at));
    }
}

fn drawn(panel: &Panel<u32>, display: [f32; 2]) -> Drawn {
    let mut frame = Frame::new();
    panel.draw(&mut frame, display, &colors());
    let mut drawn = Drawn::default();
    render::render(&frame.encode(), None, display, &mut drawn).unwrap();
    drawn
}

#[test]
fn a_message_stays_inside_whatever_its_length() {
    for display in [HD, [640., 360.]] {
        for text in ["Loaded Asylum", &"No save of this name ".repeat(20)] {
            let mut frame = Frame::new();
            draw::message(&mut frame, display, text, false, &colors(), 1.);
            let mut drawn = Drawn::default();
            render::render(&frame.encode(), None, display, &mut drawn).unwrap();
            let [[min, max]] = drawn.areas[..] else {
                panic!("one area");
            };
            assert!(min[0] > 0. && max[0] < display[0]);
            assert!(text.starts_with(drawn.texts[0].0.trim_end_matches('…')));
        }
    }
}

fn long(rows: u32) -> Panel<u32> {
    let mut pages = pages();
    pages[0].rows = (0..rows)
        .map(|row| item(&format!("row {row}"), Some(100 + row)))
        .collect();
    Panel::new(pages)
}

#[test]
fn a_long_list_scrolls_and_stays_inside() {
    for display in [HD, [1280., 720.], [3840., 2160.], [640., 360.]] {
        let mut panel = long(60);
        for row in 0..60 {
            let drawn = drawn(&panel, display);
            let name = format!("row {row}");
            assert!(
                drawn.texts.iter().any(|(text, _)| *text == name),
                "{name} at {display:?}"
            );
            let [min, max] = drawn.areas[0];
            for [from, to] in &drawn.areas {
                for axis in 0..2 {
                    assert!(
                        min[axis] <= from[axis] && to[axis] <= max[axis],
                        "{display:?}"
                    );
                }
            }
            if display[1] >= 720. {
                assert!(max[1] <= display[1], "{display:?}");
            }
            panel.press(Press::Down);
        }
    }
}

#[test]
fn nothing_is_cut_that_has_room() {
    let labels = ["Next split", "+1", "Undo", "New attempt"];
    let page = Page {
        name: "Hits",
        rows: vec![Row::Item {
            label: "ER0000.sl2".to_owned(),
            value: "Godfrey, First Elden Lord (Golden Shade)".to_owned(),
            is_current: false,
            action: Some(1),
        }],
        buttons: labels.map(|label| button(label, 1)).into(),
    };
    let drawn = drawn(&Panel::new(vec![page]), HD);
    for label in labels.into_iter().chain(["ER0000.sl2"]) {
        assert!(drawn.texts.iter().any(|(text, _)| text == label), "{label}");
    }
}

#[test]
fn the_mouse_chooses_what_is_under_it() {
    let mut panel = Panel::new(pages());
    assert_eq!(panel.click(HD), Outcome::Stay, "not moved yet");
    let place = |panel: &Panel<u32>, name: &str| {
        let drawn = drawn(panel, HD);
        let found = drawn.texts.iter().find(|(text, _)| text == name);
        found.unwrap_or_else(|| panic!("{name} isn't drawn")).1
    };
    let go = |panel: &mut Panel<u32>, to: Vec2| {
        // Into the corner first, so it's known where the pointer is.
        panel.point([-9999., -9999.], HD);
        panel.point([to[0] + 4., to[1] + 4.], HD);
        panel.click(HD)
    };
    for (name, action) in [("Rest", 2), ("Next", 4), ("Undo", 3), ("No Death", 1)] {
        let to = place(&panel, name);
        assert_eq!(go(&mut panel, to), Outcome::Chose(action), "{name}");
    }
    let to = place(&panel, "only to read");
    assert_eq!(go(&mut panel, to), Outcome::Stay);
    let to = place(&panel, "Saves");
    assert_eq!(go(&mut panel, to), Outcome::Stay);
    assert_eq!(panel.page(), Some("Saves"));
}

fn held(keys: &[u8]) -> InputState {
    let mut input = InputState {
        flags: p::INPUT_FOREGROUND | p::INPUT_SAMPLED,
        ..Default::default()
    };
    for key in keys {
        input.set_key(*key, true);
    }
    input
}

#[test]
fn held_arrows_repeat_and_the_rest_does_not() {
    let mut keys = Keys::default();
    assert_eq!(keys.look(&held(&[0x0d]), 0), [], "was held before");
    assert_eq!(keys.look(&held(&[0x0d]), 5000), []);
    assert_eq!(keys.look(&held(&[]), 5010), []);
    assert_eq!(keys.look(&held(&[0x0d]), 5020), [Press::Accept]);
    assert_eq!(keys.look(&held(&[0x0d]), 9000), []);
    let presses: usize = (0..100)
        .map(|frame| keys.look(&held(&[0x28]), 10_000 + frame * 10).len())
        .sum();
    // At once, after 380 ms, and then every 85 ms, which is 90 in steps of 10.
    assert_eq!(presses, 8);
    let mut away = held(&[0x26]);
    away.flags = p::INPUT_SAMPLED;
    assert_eq!(keys.look(&away, 20_000), [], "in another window");
}

#[test]
fn a_pad_does_everything() {
    let mut keys = Keys::default();
    let mut now = 0;
    let mut press = |buttons, left_stick| {
        let pad = Pad {
            buttons,
            left_stick,
            ..Default::default()
        };
        now += 1000;
        keys.look(&held(&[]), now);
        let mut input = held(&[]);
        input.pad = Some(pad);
        keys.look(&input, now + 500)
    };
    assert_eq!(press(0x1000, [0, 0]), [Press::Accept]);
    assert_eq!(press(0x200, [0, 0]), [Press::PageAfter]);
    assert_eq!(press(0, [3000, -32768]), [Press::Down]);
    assert_eq!(press(0, [-32768, 3000]), [Press::Left]);
    assert_eq!(press(0, [9000, 9000]), []);
}

#[test]
fn a_click_counts_once() {
    let mut keys = Keys::default();
    let mut input = held(&[]);
    input.mouse_buttons = 1;
    assert!(keys.clicked(&input));
    assert!(!keys.clicked(&input));
    assert!(!keys.clicked(&held(&[])));
    assert!(keys.clicked(&input));
    assert!(Keys::is_held(&input) && Keys::is_held(&held(&[0x1b])));
    assert!(!Keys::is_held(&held(&[0x41])));
}
