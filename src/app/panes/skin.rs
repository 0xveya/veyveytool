//! Dark Souls Remastered skin color rows in Utility.
use super::*;
use gpui::component::{
    color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
    menu::DropdownMenu as _,
};
use veyveytool_core::{
    ds1_practice::Action as Practice,
    ds1_skin::{Action as Skin, Hue, Rgb, hex},
};

/// The color picker, kept between frames so it stays open while dragging.
#[derive(Default)]
pub(in crate::app) struct SkinPicker {
    state: Option<(Entity<ColorPickerState>, Subscription)>,
    /// Picked while an earlier request was still running; only the latest counts.
    queued: Option<Rgb>,
}

fn skin(action: Skin) -> Action {
    Action::Ds1Practice(Practice::Skin(action))
}

fn color([red, green, blue]: Rgb) -> Hsla {
    rgb(u32::from_be_bytes([0, red, green, blue])).into()
}

fn to_rgb(color: Hsla) -> Rgb {
    let color = Rgba::from(color);
    [color.r, color.g, color.b].map(|channel| (channel * 255.).round() as u8)
}

/// A named row whose controls move below the name when there is no room.
fn setting(name: &'static str, controls: impl IntoElement) -> Div {
    row()
        .min_h(px(ROW_HEIGHT))
        .flex_wrap()
        .justify_between()
        .gap_x_2()
        .gap_y_1()
        .py_1()
        .border_b_1()
        .border_color(rgb(DIVIDER))
        .child(label(name).flex_none())
        .child(div().ml_auto().max_w_full().child(controls))
}

impl Desktop {
    fn pick_skin(&mut self, color: Rgb) {
        if self.practice.pending.is_some() {
            self.practice.skin_picker.queued = Some(color);
        } else {
            self.request(Request::Ds1Practice(Practice::Skin(Skin::Set(color))));
        }
    }

    /// Sends the color picked while the previous request ran.
    pub(in crate::app) fn send_queued_skin(&mut self) {
        if self.practice.pending.is_none()
            && let Some(color) = self.practice.skin_picker.queued.take()
        {
            self.pick_skin(color);
        }
    }

    fn skin_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) -> ColorPicker {
        let shown = self.snapshot.ds1_skin;
        let settled = self.practice.pending.is_none() && self.practice.skin_picker.queued.is_none();
        let (state, _) = self.practice.skin_picker.state.get_or_insert_with(|| {
            let state = cx.new(|cx| ColorPickerState::new(window, cx));
            let subscription = cx.subscribe(&state, |this, _, event, cx| {
                if let ColorPickerEvent::Change(Some(color)) = event {
                    this.pick_skin(to_rgb(*color));
                    cx.notify();
                }
            });
            (state, subscription)
        });
        let picker = state.read(cx);
        let value = picker.value();
        if let Some(value) = value.filter(|value| value.a < 1.) {
            // The picker always offers alpha, which skin does not have.
            state.update(cx, |state, cx| state.set_value(value.alpha(1.), window, cx));
        } else if settled && !picker.is_open() && value.map(to_rgb) != shown {
            // Follow the game, except under the user's hands.
            state.update(cx, |state, cx| match shown {
                Some(shown) => state.set_value(color(shown), window, cx),
                None => state.clear_value(window, cx),
            });
        }
        ColorPicker::new(state)
            .small()
            .anchor(Anchor::TopRight)
            .accessibility_label("Skin color")
            .when(shown.is_none(), |picker| picker.icon(icon("add")))
    }

    pub(super) fn skin_rows(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let settings = self.snapshot.ds1_settings.skin.clone();
        let current = self.snapshot.ds1_skin;
        let selected = self.snapshot.game == Some(context.game);
        let ready = selected && self.ready() && self.snapshot.ds1_ready;
        // A palette replaces the hue and vividness choices.
        let any_color = selected && settings.palette.is_empty();
        let desktop = cx.entity();

        let picker = ready.then(|| self.skin_picker(window, cx));
        let button = |this: &Self, id: &'static str, text: &'static str, tip, action, enabled| {
            this.button(id, text, skin(action), enabled, cx)
                .small()
                .tooltip(tip)
        };
        let colors = row()
            .gap_2()
            .child(button(
                self,
                "skin-original",
                "Original",
                "Stop random changes and restore the saved color on the next load",
                Skin::Original,
                ready && (current.is_some() || settings.random),
            ))
            .child(button(
                self,
                "skin-randomize",
                "Roll once",
                "The game saves the color with the character. Stay offline with it.",
                Skin::Randomize,
                ready,
            ))
            .children(picker);
        let color_row = setting("Color", colors);
        let reload_row = setting(
            "Show new color",
            button(
                self,
                "skin-reload",
                "Reload area",
                "Skin colors change during a loading screen. This loads the area again where you stand.",
                Skin::Reload,
                ready,
            ),
        );

        let switch = |id: &'static str,
                      name: &'static str,
                      tip: &'static str,
                      on: bool,
                      enabled: bool,
                      action: Skin| {
            let action = skin(action);
            Switch::new(id)
                .small()
                .accessibility_label(name)
                .tooltip(tip)
                .checked(on)
                .disabled(!enabled)
                .on_click(
                    cx.listener(move |this, _, window, cx| this.action(action.clone(), window, cx)),
                )
        };
        let random_row = setting(
            "New random color each load",
            switch(
                "skin-random",
                "New random skin color each load",
                if settings.random {
                    "Turn off to keep the color on screen. Original restores the saved color."
                } else {
                    "The game saves the color with the character. Stay offline with it."
                },
                settings.random,
                selected && self.practice.pending.is_none(),
                Skin::ToggleRandom,
            ),
        );
        let vivid_row = setting(
            "Vivid colors only",
            switch(
                "skin-vivid",
                "Vivid skin colors only",
                "Leaves out dark and washed-out colors",
                settings.vivid,
                any_color,
                Skin::ToggleVivid,
            ),
        );

        let hues = settings.hues.clone();
        let hue_text = match hues.len() {
            0 => "Any".to_string(),
            1 | 2 => hues
                .iter()
                .map(|hue| hue.label())
                .collect::<Vec<_>>()
                .join(", "),
            count => format!("{count} selected"),
        };
        let hue_row = setting(
            "Hues",
            Button::new("skin-hues")
                .small()
                .label(hue_text.clone())
                .accessibility_label(format!("Hues: {hue_text}"))
                .dropdown_caret(true)
                .disabled(!any_color)
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                    let mut menu = menu
                        .item(
                            Desktop::menu_action(&desktop, "Any", skin(Skin::AnyHue))
                                .checked(hues.is_empty()),
                        )
                        .separator();
                    for hue in Hue::ALL {
                        menu = menu.item(
                            Desktop::menu_action(&desktop, hue.label(), skin(Skin::ToggleHue(hue)))
                                .checked(hues.contains(&hue)),
                        );
                    }
                    menu
                }),
        );

        let mut palette = row().flex_wrap().justify_end().gap_1();
        for entry in settings.palette.iter().copied() {
            let name = hex(entry);
            palette = palette.child(
                self.button(
                    format!("skin-palette-{name}"),
                    "",
                    skin(Skin::RemoveFromPalette(entry)),
                    selected,
                    cx,
                )
                .ghost()
                .small()
                .child(
                    // The edge keeps near-black colors visible.
                    div()
                        .size(px(16.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(rgb(BORDER_STRONG))
                        .bg(color(entry)),
                )
                .accessibility_label(format!("Remove {name}"))
                .tooltip(format!("Remove {name}")),
            );
        }
        let palette_row = setting(
            "Only these colors",
            palette.child(
                self.button(
                    "skin-palette-add",
                    "Add current",
                    skin(Skin::AddToPalette(current.unwrap_or_default())),
                    ready && current.is_some_and(|color| !settings.palette.contains(&color)),
                    cx,
                )
                .small()
                .tooltip("Random changes use only the colors added here"),
            ),
        );

        column()
            .gap_2()
            .child(muted("Skin color").text_size(px(12.)).pt_3())
            .child(color_row)
            .child(reload_row)
            .child(random_row)
            .child(palette_row)
            .child(hue_row)
            .child(vivid_row)
    }
}
