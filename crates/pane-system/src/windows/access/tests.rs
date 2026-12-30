use super::super::sys::ComPtr;
use super::*;
use std::io;
use veyveytool_pane_canvas::Rect as Place;

fn description(is_checked: bool) -> Description {
    let widget = |key, role, label: &str, top, is_focused| Widget {
        key,
        role,
        label: Some(label.into()),
        area: Place::new(10., top, 110., top + 20.),
        is_focused,
    };
    Description {
        title: "veyveytool setup".into(),
        widgets: vec![
            widget(0, Role::Text, "Ready to install", 0., false),
            widget(11, Role::Checkbox { is_checked }, "Shortcut", 30., false),
            widget(1 << 40, Role::Button, "Install", 60., true),
        ],
    }
}

fn access() -> Access {
    let access = Access::new(Waker::default());
    // Not the one of a window, as nothing here needs it.
    access.set_window(ptr::without_provenance_mut(1));
    *access.shared.description() = Some(description(true));
    access
}

/// Goes from the window to its first widget and `next` further.
fn widget(access: &Access, next: usize) -> io::Result<ComPtr<Simple>> {
    let step = |from: &ComPtr<Fragment>, direction| {
        // SAFETY: `from` is alive, and gives this interface.
        unsafe { ComPtr::<Fragment>::made(|to| (from.navigate)(from.this(), direction, to)) }
    };
    let root = Reference::new(&access.shared, None);
    // SAFETY: `root` is alive, and the interfaces are those of the methods.
    unsafe {
        let root = sys::cast::<Fragment>(root.this(), &IID_FRAGMENT)?;
        let first = step(&root, TO_FIRST_CHILD);
        let widget = (0..next).fold(first, |widget, _| step(&widget?, TO_NEXT))?;
        widget.cast(&IID_SIMPLE)
    }
}

fn property(of: &ComPtr<Simple>, property: i32) -> Variant {
    let mut value = Variant::EMPTY;
    // SAFETY: `of` is alive.
    let result = unsafe { (of.get_property)(of.this(), property, &mut value) };
    assert_eq!(result, S_OK);
    value
}

fn pattern<V>(of: &ComPtr<Simple>, pattern: i32) -> io::Result<ComPtr<V>> {
    // SAFETY: `of` is alive, and the tests ask for the right one.
    unsafe { ComPtr::made(|to| (of.get_pattern)(of.this(), pattern, to)) }
}

#[test]
fn a_value_is_as_large_as_that_of_windows() {
    assert_eq!(size_of::<Variant>(), 24);
}

#[test]
fn widgets_come_one_after_the_other() {
    let access = access();
    let types = [TYPE_TEXT, TYPE_CHECKBOX, TYPE_BUTTON];
    for (next, kind) in types.into_iter().enumerate() {
        let widget = widget(&access, next).unwrap();
        let value = property(&widget, PROPERTY_CONTROL_TYPE).value;
        assert_eq!(value, kind as usize);
        let is_focusable = property(&widget, PROPERTY_IS_KEYBOARD_FOCUSABLE).value;
        assert_eq!(is_focusable != 0, kind != TYPE_TEXT);
    }
    assert!(widget(&access, 3).is_err());
}

#[test]
fn names_are_those_on_the_display() {
    let widget = widget(&access(), 2).unwrap();
    let name = property(&widget, PROPERTY_NAME).value as *mut u16;
    // SAFETY: the text has these seven letters and a zero, and is ours.
    let letters = unsafe {
        let letters = String::from_utf16_lossy(std::slice::from_raw_parts(name, 8));
        SysFreeString(name.cast());
        letters
    };
    assert_eq!(letters, "Install\0");
}

#[test]
fn only_what_can_be_clicked_is() {
    let access = access();
    let [text, checkbox, button] = [0, 1, 2].map(|next| widget(&access, next).unwrap());
    assert!(pattern::<Invoke>(&text, PATTERN_INVOKE).is_err());
    assert!(pattern::<Invoke>(&checkbox, PATTERN_INVOKE).is_err());
    assert!(pattern::<Toggle>(&button, PATTERN_TOGGLE).is_err());
    assert_eq!(access.next_request(), None);

    let toggle = pattern::<Toggle>(&checkbox, PATTERN_TOGGLE).unwrap();
    let invoke = pattern::<Invoke>(&button, PATTERN_INVOKE).unwrap();
    let mut state = 0;
    // SAFETY: both are alive.
    unsafe {
        assert_eq!((toggle.get_state)(toggle.this(), &mut state), S_OK);
        assert_eq!((toggle.toggle)(toggle.this()), S_OK);
        assert_eq!((invoke.invoke)(invoke.this()), S_OK);
    }
    assert_eq!(state, 1);
    assert_eq!(access.next_request(), Some(Request::Click(11)));
    assert_eq!(access.next_request(), Some(Request::Click(1 << 40)));
}

#[test]
fn nothing_answers_once_the_window_is_gone() {
    let access = access();
    let widget = widget(&access, 2).unwrap();
    access.close();
    let mut value = Variant::number(1);
    // SAFETY: `widget` is alive.
    let result = unsafe { (widget.get_property)(widget.this(), PROPERTY_NAME, &mut value) };
    assert_eq!((result, value.kind), (ELEMENT_NOT_AVAILABLE, 0));
}

#[test]
fn everything_is_let_go_of() {
    let access = access();
    for next in 0..3 {
        let widget = widget(&access, next).unwrap();
        drop(pattern::<Toggle>(&widget, PATTERN_TOGGLE));
        drop(pattern::<Invoke>(&widget, PATTERN_INVOKE));
    }
    assert_eq!(Arc::strong_count(&access.shared), 1);
}
