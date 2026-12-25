//! The size of the interface: Ctrl with +, - and 0, or Settings.
//!
//! GPUI scales everything given in rems with the theme's font size. [`dp`] does
//! the same for sizes given in pixels. Drawings with their own zoom, such as the
//! maps and flowcharts, keep [`px`](gpui::px).
use super::*;
use gpui::component::switch::Switch;
use std::cell::Cell;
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
    f32::from(CURRENT.load(Ordering::Relaxed)) / 100. * ZOOM.get()
}

thread_local! {
    /// The zoom of what is built or drawn right now, on top of the scale.
    static ZOOM: Cell<f32> = const { Cell::new(1.) };
}

fn at_zoom<R>(zoom: f32, run: impl FnOnce() -> R) -> R {
    let before = ZOOM.replace(zoom);
    let result = run();
    ZOOM.set(before);
    result
}

/// What `build` makes, as large as `zoom` says, text and all.
pub(super) fn zoomed(zoom: f32, build: impl FnOnce() -> AnyElement) -> AnyElement {
    let child = at_zoom(zoom, || {
        let size = dp(14.);
        div().size_full().text_size(size).child(build())
    });
    Zoomed {
        child: child.into_any_element(),
        zoom,
    }
    .into_any_element()
}

/// Lists and text fields are laid out while they are drawn, so the zoom has
/// to hold then too.
struct Zoomed {
    child: AnyElement,
    zoom: f32,
}

impl Zoomed {
    fn run<R>(
        &mut self,
        window: &mut Window,
        run: impl FnOnce(&mut AnyElement, &mut Window) -> R,
    ) -> R {
        let child = &mut self.child;
        at_zoom(self.zoom, || {
            window.with_rem_size(Some(dp(16.)), |window| run(child, window))
        })
    }
}

impl Element for Zoomed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let id = self.run(window, |child, window| child.request_layout(window, cx));
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.run(window, |child, window| child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.run(window, |child, window| child.paint(window, cx));
    }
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
