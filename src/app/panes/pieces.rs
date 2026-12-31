//! One control, drawn as a look says.
use super::*;
use gpui::component::ActiveTheme as _;
use veyveytool_core::looks::{Choice, Look, Mark, Press, Switch};

/// Something to click on a page.
pub(in crate::app) struct Piece {
    pub(in crate::app) id: SharedString,
    pub(in crate::app) name: SharedString,
    /// Whether it's on, if it's a switch.
    pub(in crate::app) on: Option<bool>,
    pub(in crate::app) ready: bool,
    /// Clicking it can't be taken back.
    pub(in crate::app) is_harmful: bool,
    /// The hotkey it has.
    pub(in crate::app) keys: Option<SharedString>,
    /// What somebody chose for it instead of the accent.
    pub(in crate::app) color: Option<u32>,
    pub(in crate::app) icon: Option<AnyElement>,
}

/// How big things in a control are beside its text.
fn share(look: &Look) -> f32 {
    f32::from(look.text) / 14.
}

/// Whether a switch or button is as wide as the others in its group, and not
/// as wide as its name.
pub(super) fn is_cell(look: &Look, is_switch: bool) -> bool {
    if is_switch {
        look.switch != Switch::Button
    } else {
        matches!(look.press, Press::Tile | Press::Row)
    }
}

/// Whether switches have nothing behind them, so that their names begin where
/// titles do.
pub(super) fn is_bare(look: &Look) -> bool {
    matches!(look.switch, Switch::Right | Switch::Left | Switch::Checkbox)
}

/// How far the name of a bare control is from its edge.
pub(super) const INSET: f32 = 8.;

fn toggle(look: &Look, on: bool, color: u32, cx: &App) -> Div {
    let size = 16. * share(look);
    let thumb = div()
        .size(dp(size - 4.))
        .rounded_full()
        .bg(cx.theme().switch_thumb);
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .w(dp(size * 1.75))
        .h(dp(size))
        .p(dp(2.))
        .rounded_full()
        .bg(if on {
            rgb(color).into()
        } else {
            cx.theme().switch
        })
        .when(on, |track| track.justify_end())
        .child(thumb)
}

fn checkbox(look: &Look, on: bool, color: u32) -> Div {
    let size = 16. * share(look);
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .size(dp(size))
        .rounded(dp(4.))
        .border_1()
        .map(|square| {
            if on {
                square.border_color(rgb(color)).bg(rgb(color)).child(
                    icon("check")
                        .size(dp(size - 2.))
                        .text_color(ON_ACCENT.rgb()),
                )
            } else {
                square.border_color(BORDER_STRONG.rgb())
            }
        })
}

impl Piece {
    /// Something to do once.
    pub(in crate::app) fn press(
        id: impl Into<SharedString>,
        name: impl Into<SharedString>,
        ready: bool,
    ) -> Self {
        Self {
            on: None,
            ..Self::switch(id, name, false, ready)
        }
    }

    pub(in crate::app) fn switch(
        id: impl Into<SharedString>,
        name: impl Into<SharedString>,
        on: bool,
        ready: bool,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            on: Some(on),
            ready,
            is_harmful: false,
            keys: None,
            color: None,
            icon: None,
        }
    }

    /// The button for it, which does nothing yet.
    pub(in crate::app) fn button(self, look: &Look, cx: &App) -> Button {
        let accent = self.color.unwrap_or(ACCENT.get());
        let on = self.on == Some(true);
        let is_switch = self.on.is_some();
        let is_link = !is_switch && look.press == Press::Link;
        let color = match () {
            () if !self.ready => MUTED.get(),
            () if self.color.is_some() => accent,
            () if self.is_harmful => BAD.get(),
            () if is_link || on && look.on == Mark::Control && !is_bare(look) => accent,
            () => TEXT.get(),
        };
        let has_dot = on
            && match look.on {
                Mark::Dot => true,
                // A toggle or box beside it says the same.
                Mark::Lit => look.switch == Switch::Tile,
                Mark::Control => false,
            };
        let dot = has_dot.then(|| {
            div()
                .flex_shrink_0()
                .size(dp(8.))
                .rounded_full()
                .bg(rgb(accent))
        });
        let is_lit = on && look.on == Mark::Lit;
        let keys = self.keys.map(kbd);
        let text = label(self.name.clone()).truncate();
        let name = match self.icon {
            Some(icon) => row().gap_2().child(icon).child(text),
            None => text,
        };
        let line = row()
            .w_full()
            .gap_2()
            .text_size(dp(f32::from(look.text)))
            .text_color(rgb(color))
            .when(is_lit, |line| line.font_weight(FontWeight::MEDIUM));
        let is_wide = is_cell(look, is_switch);
        let spring = || div().flex_1();
        let content = match self.on {
            Some(on) => match look.switch {
                Switch::Tile => (line.px_1().child(name).child(spring()))
                    .children(keys)
                    .children(dot),
                Switch::Right => (line.child(name).children(dot).child(spring()))
                    .children(keys)
                    .child(toggle(look, on, accent, cx)),
                Switch::Left => (line.child(toggle(look, on, accent, cx)).child(name))
                    .children(dot)
                    .child(spring())
                    .children(keys),
                Switch::Checkbox => (line.child(checkbox(look, on, accent)).child(name))
                    .children(dot)
                    .child(spring())
                    .children(keys),
                Switch::Button => (line.px_1().justify_center().child(name))
                    .children(dot)
                    .children(keys),
            },
            None => match look.press {
                Press::Tile | Press::Button => {
                    (line.px_1().justify_center().child(name)).children(keys)
                }
                Press::Row => (line.child(name).child(spring())).children(keys).child(
                    icon("chevron")
                        .size(dp(14. * share(look)))
                        .text_color(MUTED.rgb()),
                ),
                Press::Link => line.child(name).children(keys),
            },
        };
        let is_plain = if is_switch {
            is_bare(look)
        } else {
            matches!(look.press, Press::Row | Press::Link)
        };
        let back = if is_lit {
            Some(rgba((accent << 8) | 0x2b))
        } else if is_plain {
            None
        } else {
            Some(rgb(if is_switch { TILE.get() } else { POPUP.get() }))
        };
        // What is as wide as its name needs less around it when it's low.
        let around = if is_plain {
            INSET
        } else if look.height < 32 {
            6.
        } else {
            10.
        };
        Button::new(self.id)
            .ghost()
            .when(is_wide, |button| button.w_full())
            .h(dp(f32::from(look.height)))
            .px(dp(around))
            .rounded(dp(f32::from(look.radius)))
            .accessibility_label(self.name)
            .when(is_switch, |button| button.toggled(on))
            .selected(is_lit)
            .when_some(back, |button, back| button.bg(back))
            .when(!is_switch && look.press == Press::Button, |button| {
                button.border_1().border_color(BORDER.rgb())
            })
            .disabled(!self.ready)
            .child(content)
    }
}

/// More than this many letters in a line of choices are a list to open.
const LETTERS: usize = 60;

/// How a choice is drawn when there are these to choose from.
fn choice_of(look: &Look, choices: &[String]) -> Choice {
    let letters = || {
        (choices.iter())
            .map(|choice| choice.chars().count() + 2)
            .sum::<usize>()
    };
    match look.choice {
        Choice::Segments if choices.len() <= 6 && letters() <= LETTERS => Choice::Segments,
        Choice::Radio if choices.len() <= 12 => Choice::Radio,
        _ => Choice::Dropdown,
    }
}

/// The circle before one of several choices.
fn radio(look: &Look, on: bool, color: u32) -> Div {
    let size = 16. * share(look);
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .size(dp(size))
        .rounded_full()
        .border_1()
        .border_color(if on { rgb(color) } else { BORDER_STRONG.rgb() })
        .when(on, |circle| {
            circle.child(div().size(dp(size / 2.)).rounded_full().bg(rgb(color)))
        })
}

/// How tall lines with something else than switches and numbers are.
pub(super) fn line_height(look: &Look) -> f32 {
    f32::from(look.height) + 4.
}

impl Desktop {
    /// How the controls of a page look.
    pub(super) fn look_of(&self, context: FeatureContext) -> Look {
        let key = veyveytool_core::presets::key(context);
        self.panes.looks.of(&key)
    }

    /// One of several, which is a list to open if there are too many for
    /// anything else.
    pub(super) fn choice(
        &mut self,
        look: &Look,
        target: (FeatureContext, Selection),
        (choices, selected): (Vec<String>, Option<usize>),
        (placeholder, ready): (&'static str, bool),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = choice_of(look, &choices);
        if kind == Choice::Dropdown {
            return self
                .select(target, choices, selected, placeholder, window, cx)
                .disabled(!ready)
                .into_any_element();
        }
        choices_view(look, kind, &choices, selected, ready, |button, index| {
            let name = choices[index].clone();
            button.on_click(cx.listener(move |this, _, window, cx| {
                this.choose(target, Some(index), Some(name.clone()), window, cx);
            }))
        })
        .into_any_element()
    }

    /// A switch that has a line to itself.
    pub(super) fn switch_line(
        &self,
        look: &Look,
        piece: Piece,
        tip: impl Into<SharedString>,
        action: Action,
        cx: &Context<Self>,
    ) -> Div {
        let tip = tip.into();
        let click = cx.listener(move |this, _: &ClickEvent, window, cx| {
            this.action(action.clone(), window, cx)
        });
        if look.switch == Switch::Tile {
            return row()
                .min_h(dp(line_height(look)))
                .gap_2()
                .child(label(piece.name.clone()).flex_1())
                .child(
                    scale::switch(piece.id)
                        .accessibility_label(piece.name)
                        .tooltip(tip)
                        .checked(piece.on == Some(true))
                        .disabled(!piece.ready)
                        .on_click(move |_, window, cx| click(&ClickEvent::default(), window, cx)),
                );
        }
        let button = piece.button(look, cx).tooltip(tip).on_click(click);
        div()
            .flex()
            .when(is_bare(look), |s| s.mx(dp(-INSET)))
            .child(button)
    }

    /// A button beside others of its kind.
    pub(super) fn press(
        &self,
        look: &Look,
        id: impl Into<SharedString>,
        name: impl Into<SharedString>,
        action: Action,
        ready: bool,
        cx: &Context<Self>,
    ) -> Button {
        let (id, name) = (id.into(), name.into());
        if look.press == Press::Tile {
            return self.button(id, name, action, ready, cx);
        }
        // A line of its own is no use beside others.
        let look = Look {
            press: match look.press {
                Press::Row => Press::Button,
                press => press,
            },
            ..*look
        };
        let piece = Piece::press(id, name, ready);
        (piece.button(&look, cx)).on_click(
            cx.listener(move |this, _, window, cx| this.action(action.clone(), window, cx)),
        )
    }
}

/// `choices` beside or below each other. `click` says what picking one does.
pub(in crate::app) fn choices_view(
    look: &Look,
    kind: Choice,
    choices: &[String],
    selected: Option<usize>,
    ready: bool,
    click: impl Fn(Button, usize) -> Button,
) -> Div {
    let is_list = kind == Choice::Radio;
    let height = f32::from(look.height);
    let buttons = choices.iter().enumerate().map(|(index, name)| {
        let on = selected == Some(index);
        let color = match () {
            () if !ready => MUTED.get(),
            () if on && !is_list => ACCENT.get(),
            () => TEXT.get(),
        };
        let line = row()
            .w_full()
            .gap_2()
            .text_size(dp(f32::from(look.text)))
            .text_color(rgb(color))
            .when(is_list, |line| line.child(radio(look, on, ACCENT.get())))
            .child(label(name.clone()).truncate());
        let button = Button::new(SharedString::from(format!("choice-{index}")))
            .ghost()
            .px(dp(INSET))
            .rounded(dp(f32::from(look.radius)))
            .accessibility_label(name.clone())
            .toggled(on)
            .disabled(!ready)
            .map(|button| {
                if is_list {
                    button.w_full().h(dp(height.min(32.)))
                } else {
                    button
                        .h(dp((height - 6.).max(20.)))
                        .when(on, |button| button.bg(ACCENT.alpha(0x2b)))
                }
            })
            .child(line);
        click(button, index)
    });
    if is_list {
        column().mx(dp(-INSET)).children(buttons)
    } else {
        row()
            .flex_shrink_0()
            .p(dp(3.))
            .gap(dp(2.))
            .rounded(dp(f32::from(look.radius) + 2.))
            .bg(TILE.rgb())
            .children(buttons)
    }
}

#[cfg(test)]
mod tests {
    use super::{Choice, Look, choice_of};

    #[test]
    fn many_or_long_choices_are_a_list_to_open() {
        let of = |choice, choices: &[&str]| {
            let look = Look {
                choice,
                ..Look::default()
            };
            let choices: Vec<_> = choices.iter().map(|&choice| choice.to_owned()).collect();
            choice_of(&look, &choices)
        };
        assert_eq!(of(Choice::Segments, &["On", "Off"]), Choice::Segments);
        assert_eq!(of(Choice::Segments, &["A"; 7]), Choice::Dropdown);
        assert_eq!(
            of(Choice::Segments, &["Heirs of the Sun and the Moon"; 3]),
            Choice::Dropdown
        );
        assert_eq!(of(Choice::Radio, &["A"; 10]), Choice::Radio);
        assert_eq!(of(Choice::Radio, &["A"; 40]), Choice::Dropdown);
        assert_eq!(of(Choice::Dropdown, &["A", "B"]), Choice::Dropdown);
    }
}
