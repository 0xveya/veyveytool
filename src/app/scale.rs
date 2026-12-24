//! The size of the interface: Ctrl with +, - and 0, or Settings.
//!
//! GPUI scales everything given in rems with the theme's font size. [`dp`] does
//! the same for sizes given in pixels. Drawings with their own zoom, such as the
//! maps and flowcharts, keep [`px`](gpui::px).
use super::*;
use gpui::component::switch::Switch;
use std::sync::atomic::{AtomicU16, Ordering};
use veyveytool_core::appearance::Scale;

/// In percent. One for the app: every window has the same size.
static CURRENT: AtomicU16 = AtomicU16::new(100);

/// `value` pixels at 100%.
pub(super) fn dp(value: f32) -> Pixels {
    px(value * factor())
}

/// The other way around: `value` as it would be at 100%.
pub(super) fn units(value: Pixels) -> f32 {
    f32::from(value) / factor()
}

pub(super) fn factor() -> f32 {
    f32::from(CURRENT.load(Ordering::Relaxed)) / 100.
}

pub(super) fn apply(scale: Scale, cx: &mut App) {
    CURRENT.store(scale.percent(), Ordering::Relaxed);
    Theme::update(cx, |theme| {
        theme.font_size = dp(16.);
        theme.mono_font_size = dp(13.);
    });
    cx.refresh_windows();
}

/// A small switch. Those of the component library come in three sizes.
pub(super) fn switch(id: impl Into<ElementId>) -> Switch {
    let switch = Switch::new(id);
    match factor() {
        ..1.2 => switch.small(),
        ..1.5 => switch,
        _ => switch.large(),
    }
}

impl Desktop {
    pub(super) fn set_scale(&mut self, scale: Scale, cx: &mut Context<Self>) {
        if scale == self.ui.scale {
            return;
        }
        self.ui.scale = scale;
        apply(scale, cx);
        self.set_status(format!("Size {}%", scale.percent()), false);
        self.save_now(saver::SaveTarget::Scale, cx);
    }

    pub(super) fn scale_setting(&self, cx: &Context<Self>) -> Div {
        let step = |id: &'static str, name: &'static str, to: Option<Scale>| {
            Button::new(id)
                .ghost()
                .small()
                .icon(icon(name))
                .disabled(to.is_none())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(scale) = to {
                        this.set_scale(scale, cx);
                    }
                }))
        };
        let scale = self.ui.scale;
        row()
            .gap_1()
            .child(step("scale-down", "remove", scale.smaller()).tooltip("Ctrl+-"))
            .child(
                Button::new("scale-reset")
                    .ghost()
                    .small()
                    .label(format!("{}%", scale.percent()))
                    .tooltip("Ctrl+0")
                    .on_click(cx.listener(|this, _, _, cx| this.set_scale(Scale::default(), cx))),
            )
            .child(step("scale-up", "add", scale.larger()).tooltip("Ctrl++"))
    }
}
