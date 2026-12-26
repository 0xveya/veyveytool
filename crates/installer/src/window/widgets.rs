//! Buttons, the checkbox and the progress bar.
use super::{ACCENT, BG, BORDER_STRONG, HOVER, MUTED, SURFACE, TEXT};
use gpui_kit::base::{Button, Checkbox};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::time::Duration;

pub const BUTTON_HEIGHT: f32 = 46.;
pub const BAR_HEIGHT: f32 = 12.;

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(9.))
            .py(px(6.))
            .rounded(px(7.))
            .bg(SURFACE.rgb())
            .text_size(px(12.))
            .text_color(TEXT.rgb())
            .shadow_md()
            .child(self.0.clone())
    }
}

fn button(label: &'static str, tip: Option<SharedString>) -> Button {
    Button::new(label)
        .cursor_pointer()
        .focus_visible(|button| button.border_color(TEXT.rgb()))
        .when_some(tip, |button, tip| {
            button.tooltip(move |_, cx| cx.new(|_| Tip(tip.clone())).into())
        })
        .child(label)
}

/// The one thing to do on a page.
pub fn main_button(
    label: &'static str,
    focus: Option<&FocusHandle>,
    tip: Option<SharedString>,
) -> Button {
    button(label, tip)
        .when_some(focus, |button, focus| button.track_focus(focus))
        .size_full()
        .rounded(px(12.))
        .border_2()
        .border_color(ACCENT.rgb())
        .bg(ACCENT.rgb())
        .text_color(BG.rgb())
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .hover(|button| button.bg(rgb(0xffb3d2)).border_color(rgb(0xffb3d2)))
        .active(|button| button.bg(rgb(0xe586ad)).border_color(rgb(0xe586ad)))
}

pub fn quiet_button(label: &'static str, tip: Option<SharedString>) -> Button {
    button(label, tip)
        .h(px(34.))
        .px(px(18.))
        .rounded(px(10.))
        .border_1()
        .border_color(transparent_black())
        .text_color(MUTED.rgb())
        .hover(|button| button.bg(HOVER.rgb()).text_color(TEXT.rgb()))
}

/// A box to tick with its label, and what there is to know about it below.
pub fn checkbox(
    id: impl Into<ElementId>,
    label: SharedString,
    detail: Option<SharedString>,
    checked: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let mark = div()
        .flex_none()
        .size(px(18.))
        .rounded(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .bg(rgb(if checked { ACCENT.get() } else { SURFACE.get() }))
        .when(checked, |mark| mark.child(tick()));
    let detail = detail.map(|detail| {
        let small = div().text_size(px(12.)).text_color(MUTED.rgb());
        small.child(detail)
    });
    Checkbox::new(id)
        .checked(checked)
        .accessibility_label(label.clone())
        .on_change(move |state, _, window, cx| {
            on_change(&(state == base::CheckboxState::Checked), window, cx);
        })
        .flex()
        .items_center()
        .gap(px(11.))
        .px(px(10.))
        .py(px(6.))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|row| row.border_color(BORDER_STRONG.rgb()))
        .cursor_pointer()
        .text_color(rgb(if detail.is_some() {
            TEXT.get()
        } else {
            MUTED.get()
        }))
        .hover(|row| row.bg(HOVER.rgb()).text_color(TEXT.rgb()))
        .child(mark)
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .child(label)
                .children(detail),
        )
}

/// Shows or hides the rest of what `label` names.
pub fn fold(id: impl Into<ElementId>, label: SharedString, is_open: bool) -> Button {
    let what = if is_open { "Less" } else { "More" };
    let shape = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let at = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
            let (edge, middle) = if is_open { (8., 4.) } else { (4., 8.) };
            let mut path = PathBuilder::stroke(px(1.8));
            path.move_to(at(2., edge));
            path.line_to(at(6., middle));
            path.line_to(at(10., edge));
            if let Ok(path) = path.build() {
                window.paint_path(path, MUTED.rgb());
            }
        },
    );
    Button::new(id)
        .accessibility_label(format!("{label}: {what}"))
        .cursor_pointer()
        .flex_none()
        .size(px(30.))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|button| button.border_color(BORDER_STRONG.rgb()))
        .hover(|button| button.bg(HOVER.rgb()))
        .child(shape.size(px(12.)))
}

/// A list that scrolls. It fades at an edge that hides more; the bar beside it
/// is as visible as `shown`.
pub fn scrolling(
    scroll: &ScrollHandle,
    shown: f32,
    rows: impl IntoIterator<Item = impl IntoElement>,
) -> impl IntoElement {
    const FADE: f32 = 26.;
    let hidden = f32::from(scroll.max_offset().y);
    let above = f32::from(-scroll.offset().y).clamp(0., hidden.max(0.));
    let height = f32::from(scroll.bounds().size.height);
    let fade = |angle: f32, hidden: f32| {
        let strength = (hidden / FADE).clamp(0., 1.);
        let edge = div().absolute().left_0().right(px(8.)).h(px(FADE));
        edge.bg(linear_gradient(
            angle,
            linear_color_stop(BG.rgb().opacity(strength), 0.),
            linear_color_stop(BG.rgb().opacity(0.), 1.),
        ))
    };
    let list = div()
        .id("offers")
        .size_full()
        .pr(px(10.))
        .overflow_y_scroll()
        .track_scroll(scroll)
        .flex()
        .flex_col()
        .gap(px(2.))
        .children(rows);
    let frame = div().relative().size_full().child(list);
    frame.when(hidden > 0. && height > 0., |frame| {
        let bar = height * height / (height + hidden);
        frame
            .child(fade(180., above).top_0())
            .child(fade(0., hidden - above).bottom_0())
            .child(
                div()
                    .absolute()
                    .right_0()
                    .top(px((height - bar) * above / hidden))
                    .w(px(4.))
                    .h(px(bar))
                    .rounded_full()
                    .bg(BORDER_STRONG.rgb())
                    .opacity(shown),
            )
    })
}

fn tick() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |bounds, (), window, _| {
            let at = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
            let mut path = PathBuilder::stroke(px(2.));
            path.move_to(at(2., 6.5));
            path.line_to(at(5., 9.5));
            path.line_to(at(10., 3.));
            if let Ok(path) = path.build() {
                window.paint_path(path, BG.rgb());
            }
        },
    )
    .size(px(12.))
}

/// A light that runs along its parent again and again.
fn glint(id: &'static str, strength: f32) -> impl IntoElement {
    let light = hsla(0., 0., 1., strength);
    let half = |from: Hsla, to: Hsla| {
        div().flex_1().bg(linear_gradient(
            90.,
            linear_color_stop(from, 0.),
            linear_color_stop(to, 1.),
        ))
    };
    div()
        .absolute()
        .top_0()
        .h_full()
        .w(px(110.))
        .flex()
        .child(half(light.opacity(0.), light))
        .child(half(light, light.opacity(0.)))
        .with_animation(
            id,
            Animation::new(Duration::from_millis(1600)).repeat(),
            |glint, at| glint.left(px(-110. + 480. * at)),
        )
}

/// `filled` goes from 0 to 1.
pub fn progress_bar(filled: f32) -> impl IntoElement {
    let bar = div().relative().h_full().rounded(px(12.)).overflow_hidden();
    bar.w_full()
        .bg(SURFACE.rgb())
        .child(glint("waiting", 0.1))
        .child(
            div()
                .relative()
                .h_full()
                .w(relative(filled.clamp(0., 1.)))
                .rounded(px(12.))
                .overflow_hidden()
                .bg(linear_gradient(
                    90.,
                    linear_color_stop(rgb(0xb07cf0), 0.),
                    linear_color_stop(ACCENT.rgb(), 1.),
                ))
                .child(glint("moving", 0.4)),
        )
}
