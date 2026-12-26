//! The keyboard and mouse cheat-sheet over the 3D viewport.
use super::*;
use widgets::key_column;

const CAMERA_KEYS: [(&str, &str); 11] = [
    ("Left drag", "Orbit"),
    ("Shift + drag / Middle", "Pan (edge-glide)"),
    ("Ctrl + drag", "Zoom"),
    ("Wheel", "Zoom to cursor"),
    ("Ctrl / Shift + Wheel", "Pan H / V"),
    ("Double-click", "Center on surface"),
    ("Home", "Frame all"),
    ("F / .", "Frame selected"),
    ("P / 0", "Jump to player"),
    ("1 / 3 / 7 (+Ctrl)", "Axis views"),
    ("5", "Orthographic"),
];

const MAP_KEYS: [(&str, &str); 11] = [
    ("C", "Cut ceilings"),
    ("B / Shift+C", "Cut floors"),
    ("[ / ]", "Ceiling down / up"),
    ("Shift+[ / ]", "Floor down / up"),
    ("Ctrl / Alt + slice", "0.5 m / 12 m step"),
    ("Alt + Wheel", "Ceiling slice"),
    ("Alt+Shift + Wheel", "Floor slice"),
    ("\\", "Reset cuts"),
    ("T", "Toggle triggers"),
    ("M / Ctrl+P", "Fuzzy map picker"),
    ("? / F1 / H", "Controls"),
];

/// What each trigger colour means.
fn trigger_legend() -> Div {
    let mut legend = row()
        .flex_wrap()
        .gap_x_3()
        .gap_y_1()
        .pt_2()
        .border_t_1()
        .border_color(BORDER.rgb());
    for kind in [
        RegionKind::Boss,
        RegionKind::Hazard,
        RegionKind::Transition,
        RegionKind::Spawn,
        RegionKind::Invasion,
        RegionKind::Enemy,
        RegionKind::Trigger,
        RegionKind::Environment,
        RegionKind::Other,
    ] {
        legend = legend.child(
            row()
                .gap(dp(5.))
                .items_center()
                .child(div().size(dp(8.)).rounded_full().bg(rgb(kind.rgb_hex())))
                .child(muted(kind.label()).text_size(dp(11.))),
        );
    }
    legend
}

impl Desktop {
    /// Floating keyboard & mouse controls cheat-sheet toggled by `?` / `F1` / `H`.
    pub(super) fn map3d_help_overlay(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.maps.map3d.show_help {
            return None;
        }
        let card =
            div()
                .id("map3d-help-card")
                .w(dp(560.))
                .max_w(dp(620.))
                .p_3()
                .rounded_lg()
                .bg(SURFACE.rgb())
                .border_1()
                .border_color(BORDER.rgb())
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(
                    row()
                        .items_center()
                        .justify_between()
                        .pb_2()
                        .mb_2()
                        .border_b_1()
                        .border_color(BORDER.rgb())
                        .child(label("3D Map Controls").font_weight(FontWeight::SEMIBOLD))
                        .child(
                            Button::new("map3d-help-close")
                                .xsmall()
                                .ghost()
                                .label("×")
                                .tooltip("Close · Esc")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_map3d_help(window, cx)
                                })),
                        ),
                )
                .child(
                    row()
                        .gap_4()
                        .items_start()
                        .child(key_column("Camera", &CAMERA_KEYS))
                        .child(key_column("Slicing & Map", &MAP_KEYS)),
                )
                .child(div().mt_3().child(trigger_legend()));

        Some(
            div()
                .id("map3d-help-backdrop")
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x00000055))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.close_map3d_help(window, cx)),
                )
                .child(card)
                .into_any_element(),
        )
    }

    fn close_map3d_help(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.maps.map3d.show_help = false;
        self.maps.map3d.focus_in(window, cx);
        cx.notify();
    }
}
