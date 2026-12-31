use super::{Around, Choice, Look, Mark, Number, Press, Switch};

/// The looks there are from the start. The first one is the usual one.
pub const GIVEN: [(&str, Look); 5] = [
    ("Cards", CARDS),
    // One below the other, so that the eye goes down a single line.
    (
        "Switches",
        Look {
            switch: Switch::Right,
            press: Press::Button,
            columns: 1,
            width: 420,
            height: 36,
            space: 0,
            on: Mark::Control,
            hotkeys: true,
            radius: 6,
            ..CARDS
        },
    ),
    (
        "Checkboxes",
        Look {
            switch: Switch::Checkbox,
            press: Press::Button,
            numbers_beside: true,
            width: 170,
            height: 28,
            space: 4,
            on: Mark::Control,
            radius: 5,
            ..CARDS
        },
    ),
    // As much as possible on a small window.
    (
        "Compact",
        Look {
            press: Press::Button,
            numbers_beside: true,
            width: 140,
            height: 26,
            space: 4,
            radius: 5,
            text: 12,
            ..CARDS
        },
    ),
    (
        "Buttons",
        Look {
            switch: Switch::Button,
            number: Number::Stepper,
            press: Press::Button,
            choice: Choice::Segments,
            height: 34,
            space: 6,
            ..CARDS
        },
    ),
];

const CARDS: Look = Look {
    switch: Switch::Tile,
    number: Number::Field,
    press: Press::Tile,
    choice: Choice::Dropdown,
    columns: 0,
    numbers_beside: false,
    width: 164,
    height: 40,
    space: 8,
    around: Around::Auto,
    titles: true,
    on: Mark::Lit,
    hotkeys: false,
    radius: 8,
    text: 14,
};
