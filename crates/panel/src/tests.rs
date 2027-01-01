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
        search: None,
        rows: vec![item("Asylum", Some(10)), item("Gargoyles", Some(11))],
        buttons: vec![],
    };
    if let Row::Item { is_current, .. } = &mut saves.rows[1] {
        *is_current = true;
    }
    vec![
        Page {
            name: "Practice",
            search: None,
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

fn panel(pages: Vec<Page<u32>>) -> Panel<u32> {
    let mut panel = Panel::new(HD);
    panel.update(pages);
    panel.open(None);
    panel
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
    let mut panel = panel(pages());
    let all = [Accept, Down, Accept, Down, Accept, Right, Accept];
    assert_eq!(press(&mut panel, &all), [1, 2, 3, 4]);
    assert_eq!(press(&mut panel, &[Left, Accept, Up, Accept]), [3, 2]);
    // From the last one to the title, and past it.
    press(&mut panel, &[Down, Down]);
    assert_eq!(panel.focus, Some(Focus::Title));
    assert_eq!(press(&mut panel, &[Up, Accept, Down, Down, Accept]), [3, 1]);
    assert_eq!(panel.press(Back), Outcome::Close);
}

#[test]
fn left_and_right_go_from_window_to_window() {
    use Press::*;
    let mut panel = panel(pages());
    // The other one starts at what's going on.
    assert_eq!(press(&mut panel, &[Right, Accept]), [11]);
    assert_eq!(panel.page(), Some("Saves"));
    assert_eq!(press(&mut panel, &[Right, Accept]), [1]);
    // Past the last button as well.
    press(&mut panel, &[Up, Up, Right, Right]);
    assert_eq!(panel.page(), Some("Saves"));
    // Where they are counts, not which one is first.
    panel.move_to((Kind::Window, 0), [1500., 40.]);
    assert_eq!(panel.beside(false), 0);
}

#[test]
fn pages_go_from_heading_to_heading() {
    use Press::*;
    let mut pages = pages();
    let title = |text: &str| Row::Title(text.to_owned());
    pages[0].rows = vec![
        item("top", Some(9)),
        title("Player"),
        item("a", Some(1)),
        item("b", Some(2)),
        title("Game"),
        item("c", Some(3)),
        title("Empty"),
    ];
    let mut panel = panel(pages);
    let all = [
        PageAfter, Accept, PageAfter, Accept, PageAfter, Accept, PageBefore, Accept,
    ];
    assert_eq!(press(&mut panel, &all), [3, 1, 3, 1]);
    // Without any it goes on by some rows.
    let mut long = long(60);
    assert_eq!(press(&mut long, &[PageAfter, Accept]), [108]);
    assert_eq!(press(&mut long, &[PageBefore, PageBefore, Accept]), [100]);
}

#[test]
fn it_opens_where_it_was_or_where_it_should() {
    use Press::*;
    let mut panel = panel(pages());
    press(&mut panel, &[Right]);
    panel.update(vec![]);
    panel.close();
    panel.update(pages());
    panel.open(None);
    assert_eq!(panel.page(), Some("Saves"));
    panel.open(Some("Practice"));
    assert!(press(&mut panel, &[Up, Accept, Down]).is_empty(), "folded");
    assert!(panel.take_moved().unwrap().windows["Practice"].is_folded);
    // Whoever asks for a window wants to see it.
    panel.open(None);
    assert!(panel.is_folded(0));
    panel.open(Some("Practice"));
    assert!(!panel.is_folded(0));
}

#[test]
fn new_content_keeps_the_window_and_the_place() {
    use Press::*;
    let mut panel = panel(pages());
    press(&mut panel, &[Right, Up]);
    let mut changed = pages();
    changed.swap(0, 1);
    panel.update(changed);
    assert_eq!(press(&mut panel, &[Accept, Down]), [10]);
    // The focused row is gone: the one above it.
    let mut shorter = pages();
    shorter[1].rows.pop();
    panel.update(shorter);
    assert_eq!(press(&mut panel, &[Accept]), [10]);
    // The window is gone, too.
    panel.update(pages()[..1].to_vec());
    assert_eq!(panel.page(), Some("Practice"));
    panel.update(vec![]);
    assert_eq!(panel.press(Down), Outcome::Stay);
    assert_eq!(panel.press(Back), Outcome::Close);
    panel.draw(&mut Frame::new(), &colors(), 1.);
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

fn drawn(panel: &Panel<u32>, is_open: bool) -> Drawn {
    let mut frame = Frame::new();
    panel.draw(&mut frame, &colors(), f32::from(u8::from(is_open)));
    let mut drawn = Drawn::default();
    render::render(&frame.encode(), None, panel.display, &mut drawn).unwrap();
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
    panel(pages)
}

fn is_inside(drawn: &Drawn, display: [f32; 2]) -> bool {
    (drawn.areas.iter())
        .all(|[min, max]| (0..2).all(|axis| min[axis] >= 0. && max[axis] <= display[axis] + 0.01))
}

#[test]
fn windows_fit_beside_each_other() {
    for display in [HD, [1280., 720.], [1920., 1200.], [1024., 768.]] {
        let page = |name| Page {
            name,
            ..pages().remove(0)
        };
        let mut panel = panel(["A", "B", "C", "D", "E", "F"].map(page).into());
        panel.resize(display);
        let all = [0, 1, 2, 3, 4, 5].map(|at| panel.window(at).unwrap().whole);
        for pair in all.windows(2) {
            assert!(pair[0].max[0] < pair[1].min[0], "{display:?}");
        }
        assert!(all[5].max[0] <= display[0]);
    }
}

#[test]
fn a_long_list_scrolls_and_stays_inside() {
    for display in [HD, [1280., 720.], [3840., 2160.], [640., 360.]] {
        let mut panel = long(60);
        panel.resize(display);
        let there = (0..60).map(|row| (row, Press::Down));
        let back = (1..59).rev().map(|row| (row, Press::Up));
        for (row, press) in there.chain([(59, Press::Up)]).chain(back) {
            let drawn = drawn(&panel, true);
            let name = format!("row {row}");
            let is_shown = drawn.texts.iter().any(|(text, _)| *text == name);
            assert!(is_shown, "{name} at {display:?}");
            assert!(is_inside(&drawn, display), "{display:?}");
            if (row, press) != (59, Press::Down) {
                panel.press(press);
            }
        }
    }
}

#[test]
fn nothing_is_cut_that_has_room() {
    let labels = ["Next split", "+1", "Undo", "New attempt"];
    let page = Page {
        name: "Hits",
        search: None,
        rows: vec![Row::Item {
            label: "ER0000.sl2".to_owned(),
            value: "Godfrey, First Elden Lord (Golden Shade)".to_owned(),
            is_current: false,
            action: Some(1),
        }],
        buttons: labels.map(|label| button(label, 1)).into(),
    };
    let drawn = drawn(&panel(vec![page]), true);
    for label in labels.into_iter().chain(["ER0000.sl2"]) {
        assert!(drawn.texts.iter().any(|(text, _)| text == label), "{label}");
    }
}

/// Moves the pointer there, whatever it did before.
fn go(panel: &mut Panel<u32>, to: Vec2) {
    // Into the corner first, so it's known where the pointer is.
    panel.point([-9999., -9999.]);
    panel.point(to);
}

fn click(panel: &mut Panel<u32>, to: Vec2) -> Outcome<u32> {
    go(panel, to);
    let outcome = panel.mouse(true);
    panel.mouse(false);
    outcome
}

fn place(panel: &Panel<u32>, name: &str) -> Vec2 {
    let drawn = drawn(panel, true);
    let found = drawn.texts.iter().find(|(text, _)| text == name);
    let [x, y] = found.unwrap_or_else(|| panic!("{name} isn't drawn")).1;
    [x + 4., y + 4.]
}

#[test]
fn the_mouse_chooses_what_is_under_it() {
    let mut panel = panel(pages());
    assert_eq!(panel.mouse(true), Outcome::Stay, "not moved yet");
    for (name, action) in [("Rest", 2), ("Next", 4), ("Undo", 3), ("Gargoyles", 11)] {
        let to = place(&panel, name);
        assert_eq!(click(&mut panel, to), Outcome::Chose(action), "{name}");
    }
    let to = place(&panel, "only to read");
    assert_eq!(click(&mut panel, to), Outcome::Stay);
    // A click on the title folds the window.
    let to = place(&panel, "Saves");
    click(&mut panel, to);
    assert!(panel.is_folded(1));
    assert!(
        !drawn(&panel, true)
            .texts
            .iter()
            .any(|(text, _)| text == "Asylum")
    );
    click(&mut panel, to);
    assert!(!panel.is_folded(1));
}

#[test]
fn the_wheel_scrolls_what_is_under_it() {
    let mut panel = long(60);
    let to = place(&panel, "row 3");
    go(&mut panel, to);
    panel.turn(-1.);
    assert_eq!(panel.press(Press::Accept), Outcome::Chose(106));
    panel.turn(50.);
    assert_eq!(panel.press(Press::Accept), Outcome::Chose(103));
    panel.turn(-50.);
    let texts = drawn(&panel, true).texts;
    assert!(texts.iter().any(|(text, _)| text == "row 59"));
}

#[test]
fn windows_are_dragged_at_their_title_and_stay_inside() {
    let mut panel = panel(pages());
    let to = place(&panel, "Practice");
    go(&mut panel, to);
    panel.mouse(true);
    panel.point([600., 300.]);
    assert_eq!(panel.take_moved(), None, "still held");
    panel.mouse(false);
    let moved = panel.take_moved().unwrap();
    assert!(!moved.windows["Practice"].is_folded);
    let window = panel.window(0).unwrap().whole;
    assert_eq!(window.min, [624., 340.]);
    assert_eq!(panel.take_moved(), None);
    go(&mut panel, [634., 350.]);
    panel.mouse(true);
    panel.point([9999., 9999.]);
    panel.mouse(false);
    assert_eq!(panel.window(0).unwrap().whole.max, [1920., 1080.]);
    // As far from the edges in a picture of another size.
    panel.resize([1280., 720.]);
    assert_eq!(panel.window(0).unwrap().whole.max, [1280., 720.]);
}

fn kept(lines: usize, footer: &str) -> Piece {
    Piece {
        name: "What is on",
        place: Place::new(Along::end(16.), Along::end(150.)),
        lines: (0..lines)
            .map(|line| Line::new(format!("Change {line}"), "viewed"))
            .collect(),
        footer: footer.to_owned(),
        is_kept: true,
    }
}

/// However it was arranged, or a file says it was.
#[test]
fn what_is_on_can_always_be_read() {
    let hostile = Place {
        x: Along::start(-5000.),
        y: Along::end(9e9),
        scale: 0.01,
        is_folded: true,
    };
    for display in [HD, [3840., 2160.], [1280., 720.], [640., 360.]] {
        // As many don't fit in the smallest.
        let most = if display[1] < 700. { 12 } else { 80 };
        for lines in [0, 1, 12, most] {
            let mut panel = panel(pages());
            panel.resize(display);
            panel.show_pieces(vec![kept(lines, "V1-BEHDgJxHEw")]);
            let pieces = [("What is on".to_owned(), hostile)].into();
            panel.arrange_as(Arrangement {
                pieces,
                ..Default::default()
            });
            for is_open in [false, true] {
                let mut frame = Frame::new();
                panel.draw(&mut frame, &colors(), f32::from(u8::from(is_open)));
                let drawn = drawn(&panel, is_open);
                assert!(is_inside(&drawn, display), "{lines} at {display:?}");
                // Above the windows.
                let last = &drawn.texts[drawn.texts.len() - 1];
                assert_eq!(last.0, "V1-BEHDgJxHEw");
                let count =
                    |text: &str| drawn.texts.iter().filter(|t| t.0.starts_with(text)).count();
                assert_eq!(count("Change"), lines, "{display:?}");
            }
            let layout = panel.hud[0].layout(&panel.arrangement, display);
            assert!(layout.size() >= 14.);
        }
    }
}

#[test]
fn a_code_alone_is_only_a_small_text() {
    let mut panel = panel(pages());
    panel.show_pieces(vec![kept(0, "V1-BEHDgJxHEw")]);
    let drawn = drawn(&panel, false);
    assert_eq!(drawn.texts.len(), 1);
    for display in [HD, [1280., 720.]] {
        let layout = panel.hud[0].layout(&panel.arrangement, display);
        assert_eq!(layout.size(), 14.);
        assert!(layout.whole.size()[1] < 20.);
    }
}

#[test]
fn a_piece_only_shows_up_with_something_in_it() {
    let mut panel = panel(pages());
    panel.show_pieces(vec![kept(0, "")]);
    assert!(drawn(&panel, false).texts.is_empty());
    panel.arrange();
    let texts = drawn(&panel, true).texts;
    assert!(texts.iter().any(|(text, _)| text == "What is on"));
}

#[test]
fn everything_is_arranged_without_a_mouse() {
    use Press::*;
    let mut panel = panel(pages());
    panel.show_pieces(vec![kept(2, "V1-BEHDgJxHEw")]);
    let start = panel.handle((Kind::Piece, 0)).unwrap().min;
    panel.arrange();
    press(&mut panel, &[Left, Left, Up]);
    let now = panel.handle((Kind::Piece, 0)).unwrap().min;
    assert_eq!(now, [start[0] - 16., start[1] - 8.]);
    // Faster while it's held.
    panel.press_again(Left, 6);
    let held = panel.handle((Kind::Piece, 0)).unwrap().min;
    assert_eq!(held[0], now[0] - 32.);
    press(&mut panel, &[Larger]);
    assert_eq!(panel.arrangement.pieces["What is on"].scale, 1.1);
    // The windows come after the pieces.
    press(&mut panel, &[PageAfter, Down, PageBefore, PageBefore, Down]);
    let moved = panel.take_moved().unwrap();
    assert_eq!(moved.windows.len(), 2);
    assert_eq!(panel.press(Back), Outcome::Stay, "ends arranging");
    assert_eq!(panel.press(Back), Outcome::Close);
}

#[test]
fn pieces_snap_to_the_edges() {
    let mut panel = panel(pages());
    panel.show_pieces(vec![kept(2, "V1-BEHDgJxHEw")]);
    panel.arrange();
    let from = panel.handle((Kind::Piece, 0)).unwrap().min;
    go(&mut panel, [from[0] + 5., from[1] + 5.]);
    panel.mouse(true);
    panel.point([22. - from[0], 9. - from[1]]);
    panel.mouse(false);
    assert_eq!(panel.handle((Kind::Piece, 0)).unwrap().min, [16., 16.]);
    let done = panel.done().middle();
    click(&mut panel, done);
    assert_eq!(panel.arranging, None);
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
    assert_eq!(keys.look(&held(&[0x0d]), 0, false), [], "was held before");
    assert_eq!(keys.look(&held(&[0x0d]), 5000, false), []);
    assert_eq!(keys.look(&held(&[]), 5010, false), []);
    assert_eq!(keys.look(&held(&[0x0d]), 5020, false), [(Press::Accept, 0)]);
    assert_eq!(keys.look(&held(&[0x0d]), 9000, false), []);
    let presses: Vec<_> = (0..100)
        .flat_map(|frame| keys.look(&held(&[0x28]), 10_000 + frame * 10, false))
        .collect();
    // At once, after 380 ms, and then every 85 ms, which is 90 in steps of 10.
    let all: Vec<_> = (0..8).map(|times| (Press::Down, times)).collect();
    assert_eq!(presses, all);
    let mut away = held(&[0x26]);
    away.flags = p::INPUT_SAMPLED;
    assert_eq!(keys.look(&away, 20_000, false), [], "in another window");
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
        keys.look(&held(&[]), now, false);
        let mut input = held(&[]);
        input.pad = Some(pad);
        let pressed = keys.look(&input, now + 500, false);
        pressed
            .into_iter()
            .map(|(press, _)| press)
            .collect::<Vec<_>>()
    };
    assert_eq!(press(0x1000, [0, 0]), [Press::Accept]);
    assert_eq!(press(0x200, [0, 0]), [Press::PageAfter]);
    assert_eq!(press(0x8000, [0, 0]), [Press::Larger]);
    assert_eq!(press(0, [3000, -32768]), [Press::Down]);
    assert_eq!(press(0, [-32768, 3000]), [Press::Left]);
    assert_eq!(press(0, [9000, 9000]), []);
}

#[test]
fn a_click_counts_once() {
    let mut keys = Keys::default();
    let mut input = held(&[]);
    input.mouse_buttons = 1;
    assert_eq!(keys.mouse(&input), Some(true));
    assert_eq!(keys.mouse(&input), None);
    assert_eq!(keys.mouse(&held(&[])), Some(false));
    assert_eq!(keys.mouse(&input), Some(true));
    assert!(Keys::is_held(&input) && Keys::is_held(&held(&[0x1b])));
    assert!(!Keys::is_held(&held(&[0x41])));
}

#[test]
fn a_window_that_unfolds_covers_everything_in_it() {
    let mut panel = panel(pages());
    let motion = Motion {
        entrance: Entrance::Unfold,
        dims: false,
        ..Default::default()
    };
    assert!(panel.move_like(motion) && !panel.move_like(motion));
    for shown in [0.001, 0.2, 0.5, 0.8, 0.99] {
        let mut frame = Frame::new();
        panel.draw(&mut frame, &colors(), shown);
        assert!(!frame.is_empty());
        let mut drawn = Seen::default();
        render::render(&frame.encode(), None, HD, &mut drawn).unwrap();
        let bottom = drawn.areas.iter().map(|area| area[1][1]);
        let bottom = bottom.fold(0., f32::max);
        for (text, at) in &drawn.texts {
            assert!(at[1] < bottom, "{text} at {shown}");
        }
    }
}

/// Only what has a color.
#[derive(Default)]
struct Seen(Drawn);

impl std::ops::Deref for Seen {
    type Target = Drawn;
    fn deref(&self) -> &Drawn {
        &self.0
    }
}

impl Painter for Seen {
    fn line(&mut self, _: Vec2, _: Vec2, _: Color, _: f32) {}
    fn polyline(&mut self, _: &[Vec2], _: Color, _: f32, _: bool) {}
    fn fill_convex(&mut self, _: &[Vec2], _: Color) {}
    fn circle(&mut self, _: Vec2, _: f32, _: Color, _: f32, _: u32, _: bool) {}
    fn rect(&mut self, min: Vec2, max: Vec2, color: Color, _: f32, _: f32, _: bool) {
        if color.to_rgba()[3] > 0 {
            self.0.areas.push([min, max]);
        }
    }
    fn text(&mut self, at: Vec2, color: Color, _: f32, text: &str, _: bool) {
        if color.to_rgba()[3] > 0 {
            self.0.texts.push((text.to_owned(), at));
        }
    }
}

fn searched(text: &str) -> Panel<u32> {
    let mut all = pages();
    all[1].search = Some(text.to_owned());
    let mut panel = Panel::new(HD);
    panel.update(all);
    panel.open(Some("Saves"));
    panel
}

fn told(text: &str) -> Outcome<u32> {
    Outcome::Searched("Saves", text.to_owned())
}

#[test]
fn typing_searches_and_enter_goes_to_what_was_found() {
    let mut panel = searched("");
    assert!(!panel.is_typing());
    // The space bar still chooses.
    assert_eq!(panel.enter(" "), Outcome::Stay);
    assert_eq!(panel.enter("g"), told("g"));
    assert!(panel.is_typing());
    assert_eq!(panel.enter("a r"), told("ga r"));
    assert_eq!(panel.press(Press::Erase), told("ga "));
    assert_eq!(press(&mut panel, &[Press::Accept, Press::Accept]), [10]);
    // Nothing else can be searched.
    press(&mut panel, &[Press::Left]);
    assert_eq!(panel.enter("x"), Outcome::Stay);
    assert!(!panel.is_typing());
}

#[test]
fn what_was_typed_stays_until_the_app_knows_it() {
    let search = |panel: &Panel<u32>| panel.pages[1].search.clone().unwrap();
    let update = |panel: &mut Panel<u32>, text: &str| {
        let mut all = pages();
        all[1].search = Some(text.to_owned());
        panel.update(all);
    };
    let mut panel = searched("");
    panel.enter("si");
    panel.enter("f");
    // An answer to the first letters.
    update(&mut panel, "si");
    assert_eq!(search(&panel), "sif");
    update(&mut panel, "sif");
    // Something else was searched for in the app.
    update(&mut panel, "gwyn");
    assert_eq!(search(&panel), "gwyn");
    panel.close();
    panel.open(None);
    assert_eq!(search(&panel), "gwyn");
}

#[test]
fn a_mouse_that_moves_doesnt_end_a_search() {
    let mut panel = searched("sif");
    let window = panel.window(1).unwrap();
    let (field, row) = (window.search.unwrap(), window.rows[1].1);
    panel.point_at([0., 0.]);
    panel.point_at(field.middle());
    assert_eq!(panel.mouse(true), Outcome::Stay);
    panel.mouse(false);
    panel.point_at(row.middle());
    assert_eq!(panel.enter(" "), told("sif "));
    assert_eq!(panel.mouse(true), Outcome::Chose(11));
    panel.mouse(false);
    panel.point_at(window.clear().unwrap().middle());
    assert_eq!(panel.mouse(true), told(""));
}

#[test]
fn keys_that_type_do_nothing_else() {
    let held = |key: u8| {
        let mut input = InputState {
            flags: p::INPUT_FOREGROUND,
            ..Default::default()
        };
        input.set_key(key, true);
        input
    };
    let pressed = |key: u8, is_typing: bool| {
        let mut keys = Keys::default();
        keys.look(&InputState::default(), 0, is_typing);
        let pressed = keys.look(&held(key), 10, is_typing);
        pressed.first().map(|(press, _)| *press)
    };
    let (space, erase, minus, enter) = (0x20, 0x08, 0xbd, 0x0d);
    assert_eq!(pressed(space, false), Some(Press::Accept));
    assert_eq!(pressed(space, true), None);
    assert_eq!(pressed(minus, true), None);
    assert_eq!(pressed(erase, false), Some(Press::Back));
    assert_eq!(pressed(erase, true), Some(Press::Erase));
    assert_eq!(pressed(enter, true), Some(Press::Accept));
}
