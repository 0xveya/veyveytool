//! A color wheel, right under the color it's for: the hue on a ring, how
//! strong and how light it is in the square within, and the color as text.
use super::{overlay::Ink, *};
use gpui::{Bounds, MouseMoveEvent, MouseUpEvent, canvas, linear_color_stop, linear_gradient};
use std::{cell::Cell, f32::consts::TAU};
use veyveytool_hits::{Color, Paint};
use veyveytool_theme::Role;

/// How much of the wheel's radius its ring takes.
const RING: f32 = 0.2;
const SIZE: f32 = 168.;
/// The ring is painted in this many pieces.
const PIECES: usize = 120;

/// A color that can be chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum Swatch {
    Look(Paint),
    Overlay(Ink),
    /// A color of the app.
    Theme(Role),
}

#[derive(Clone, Debug)]
pub(in crate::app) enum WheelEdit {
    /// Show the wheel for this color, or hide it again.
    Open(Swatch),
    /// Back to the color it has at first.
    Plain(Swatch),
}

/// Hue, strength and light, each from 0 to 1. A gray keeps its hue.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Hsv {
    h: f32,
    s: f32,
    v: f32,
}

impl Hsv {
    fn of(Color(color): Color) -> Self {
        let [_, r, g, b] = color.to_be_bytes().map(|part| f32::from(part) / 255.);
        let v = r.max(g).max(b);
        let much = v - r.min(g).min(b);
        if much <= 0. {
            return Self { h: 0., s: 0., v };
        }
        let h = if v == r {
            (g - b) / much
        } else if v == g {
            (b - r) / much + 2.
        } else {
            (r - g) / much + 4.
        };
        Self {
            h: (h / 6.).rem_euclid(1.),
            s: much / v,
            v,
        }
    }

    fn color(self) -> Color {
        let part = |shift: f32| {
            let at = (self.h * 6. + shift).rem_euclid(6.);
            let less = at.min(4. - at).clamp(0., 1.);
            (self.v * (1. - self.s * less) * 255.).round() as u8
        };
        Color(u32::from_be_bytes([0, part(5.), part(3.), part(1.)]))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Ring,
    Square,
}

/// Where the parts of the wheel are.
#[derive(Clone, Copy, Debug, Default)]
struct Shape {
    middle: Point<Pixels>,
    outer: f32,
    inner: f32,
    /// Half a side of the square.
    half: f32,
}

impl Shape {
    fn new(bounds: Bounds<Pixels>) -> Self {
        let outer = f32::from(bounds.size.width.min(bounds.size.height)) / 2.;
        let inner = outer * (1. - RING);
        Self {
            middle: bounds.center(),
            outer,
            inner,
            half: (inner - outer * 0.05) / 2f32.sqrt(),
        }
    }

    fn away(&self, at: Point<Pixels>) -> (f32, f32) {
        (
            f32::from(at.x - self.middle.x),
            f32::from(at.y - self.middle.y),
        )
    }

    fn part(&self, at: Point<Pixels>) -> Option<Part> {
        let (x, y) = self.away(at);
        let far = x.hypot(y);
        if x.abs() <= self.half && y.abs() <= self.half {
            Some(Part::Square)
        } else if (self.inner..=self.outer).contains(&far) {
            Some(Part::Ring)
        } else {
            None
        }
    }

    /// The color where the pointer is, which may be outside of the part.
    fn pick(&self, part: Part, at: Point<Pixels>, hsv: Hsv) -> Hsv {
        let (x, y) = self.away(at);
        match part {
            Part::Ring => Hsv {
                h: (y.atan2(x) / TAU).rem_euclid(1.),
                ..hsv
            },
            Part::Square => {
                let along = |by: f32| ((by / self.half + 1.) / 2.).clamp(0., 1.);
                Hsv {
                    s: along(x),
                    v: 1. - along(y),
                    ..hsv
                }
            }
        }
    }

    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        point(self.middle.x + px(x), self.middle.y + px(y))
    }

    fn paint(&self, hsv: Hsv, window: &mut Window) {
        let pure = |h: f32| rgb(Hsv { h, s: 1., v: 1. }.color().0);
        for piece in 0..PIECES {
            // They overlap a little, so that no gaps can be seen.
            let turn = |piece: f32| (piece / PIECES as f32 * TAU).sin_cos();
            let ((y, x), (next_y, next_x)) = (turn(piece as f32), turn(piece as f32 + 1.4));
            let mut path = PathBuilder::fill();
            path.move_to(self.at(x * self.inner, y * self.inner));
            path.line_to(self.at(x * self.outer, y * self.outer));
            path.line_to(self.at(next_x * self.outer, next_y * self.outer));
            path.line_to(self.at(next_x * self.inner, next_y * self.inner));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, pure(piece as f32 / PIECES as f32));
            }
        }
        let side = px(self.half * 2.);
        let square = Bounds::new(self.at(-self.half, -self.half), size(side, side));
        let from = |color: u32| (linear_color_stop(rgb(color), 0.), rgba(color << 8));
        let (white, no_white) = from(0xff_ffff);
        let (black, no_black) = from(0);
        for background in [
            pure(hsv.h).into(),
            linear_gradient(90., white, linear_color_stop(no_white, 1.)),
            linear_gradient(0., black, linear_color_stop(no_black, 1.)),
        ] {
            window.paint_quad(fill(square, background).corner_radii(px(3.)));
        }
        let (y, x) = (hsv.h * TAU).sin_cos();
        let between = (self.inner + self.outer) / 2.;
        let along = |much: f32| (much * 2. - 1.) * self.half;
        self.mark(self.at(x * between, y * between), pure(hsv.h), window);
        self.mark(
            self.at(along(hsv.s), -along(hsv.v)),
            rgb(hsv.color().0),
            window,
        );
    }

    /// A dot that can be seen on any color.
    fn mark(&self, at: Point<Pixels>, color: Rgba, window: &mut Window) {
        for (much, color) in [
            (0.1, rgb(0x10_1010)),
            (0.085, rgb(0xff_ffff)),
            (0.06, color),
        ] {
            let far = px(self.outer * much);
            let around = Bounds::new(point(at.x - far, at.y - far), size(far * 2., far * 2.));
            window.paint_quad(fill(around, color).corner_radii(far));
        }
    }
}

/// The wheel that's open.
pub(super) struct Wheel {
    of: Swatch,
    hsv: Hsv,
    /// The part that's dragged, and the color that was chosen before.
    held: Option<(Part, Option<Color>)>,
    shape: Rc<Cell<Shape>>,
    text: Entity<InputState>,
    _typed: Subscription,
}

impl Hits {
    pub(in crate::app) fn close_wheel(&mut self) -> bool {
        self.wheel.take().is_some()
    }
}

impl Desktop {
    fn swatch(&self, swatch: Swatch) -> (Color, bool) {
        match swatch {
            Swatch::Look(paint) => {
                let look = &self.hits.look;
                let shown = look::paint(look, paint, ACCENT.get());
                (look::to_color(shown.into()), look.color(paint).is_some())
            }
            Swatch::Overlay(ink) => self.overlay_color(ink),
            Swatch::Theme(role) => self.theme_color(role),
        }
    }

    fn set_swatch(&mut self, swatch: Swatch, color: Option<Color>, cx: &mut Context<Self>) {
        match swatch {
            Swatch::Look(paint) => self.set_paint(paint, color, cx),
            Swatch::Overlay(ink) => self.set_ink(ink, color, cx),
            Swatch::Theme(role) => self.set_theme_color(role, color, cx),
        }
    }

    pub(super) fn edit_wheel(
        &mut self,
        edit: WheelEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match edit {
            WheelEdit::Open(of) if self.hits.wheel.as_ref().is_some_and(|open| open.of == of) => {
                self.hits.wheel = None;
            }
            WheelEdit::Open(of) => {
                let color = self.swatch(of).0;
                let text = cx.new(|cx| {
                    let mut text = InputState::new(window, cx).placeholder("#rrggbb");
                    text.set_value(color.to_string(), window, cx);
                    text
                });
                let typed = cx.subscribe(&text, |this, text, event, cx| {
                    let color = Color::parse(&text.read(cx).value());
                    if let (InputEvent::Change, Some(color), Some(wheel)) =
                        (event, color, &mut this.hits.wheel)
                        && wheel.hsv.color() != color
                    {
                        wheel.hsv = Hsv::of(color);
                        let of = wheel.of;
                        this.set_swatch(of, Some(color), cx);
                    }
                });
                self.hits.wheel = Some(Wheel {
                    of,
                    hsv: Hsv::of(color),
                    held: None,
                    shape: Rc::default(),
                    text,
                    _typed: typed,
                });
            }
            WheelEdit::Plain(of) => {
                self.set_swatch(of, None, cx);
                let color = self.swatch(of).0;
                self.show_on_wheel(of, color, window, cx);
            }
        }
        cx.notify();
    }

    fn show_on_wheel(&mut self, of: Swatch, color: Color, window: &mut Window, cx: &mut App) {
        if let Some(wheel) = self.hits.wheel.as_mut().filter(|wheel| wheel.of == of) {
            wheel.hsv = Hsv::of(color);
            let text = color.to_string();
            (wheel.text).update(cx, |state, cx| state.set_value(text, window, cx));
        }
    }

    fn turn_wheel(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(wheel) = &mut self.hits.wheel else {
            return;
        };
        let Some((part, _)) = wheel.held else {
            return;
        };
        wheel.hsv = wheel.shape.get().pick(part, at, wheel.hsv);
        let (of, color) = (wheel.of, wheel.hsv.color());
        let text = color.to_string();
        (wheel.text).update(cx, |state, cx| state.set_value(text, window, cx));
        self.set_swatch(of, Some(color), cx);
        cx.notify();
    }

    /// Take back what's being dragged.
    pub(in crate::app) fn let_go_of_wheel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(wheel) = &mut self.hits.wheel else {
            return false;
        };
        let Some((_, before)) = wheel.held.take() else {
            return false;
        };
        let of = wheel.of;
        self.set_swatch(of, before, cx);
        let color = self.swatch(of).0;
        self.show_on_wheel(of, color, window, cx);
        true
    }

    /// A color with its name, and the wheel if it's open.
    pub(in crate::app) fn color_line(
        &self,
        of: Swatch,
        name: &'static str,
        hint: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let act = |edit| Action::Hits(HitsAction::Wheel(edit));
        let (color, is_own) = self.swatch(of);
        let wheel = self.hits.wheel.as_ref().filter(|wheel| wheel.of == of);
        let plain = is_own.then(|| {
            self.icon_button(
                format!("color-plain-{name}"),
                "undo",
                "Default color",
                act(WheelEdit::Plain(of)),
                true,
                cx,
            )
            .small()
        });
        let swatch = self
            .button(
                format!("color-{name}"),
                "",
                act(WheelEdit::Open(of)),
                true,
                cx,
            )
            .ghost()
            .small()
            .selected(wheel.is_some())
            .accessibility_label(format!("{name}: {color}"))
            .child(
                div()
                    .w(dp(28.))
                    .h(dp(16.))
                    .rounded(dp(4.))
                    .border_1()
                    .border_color(BORDER_STRONG.rgb())
                    .bg(rgb(color.0)),
            );
        column()
            .child(
                row()
                    .min_h(dp(32.))
                    .gap_2()
                    .child(label(name).flex_1().truncate())
                    .children(hint)
                    .children(plain)
                    .child(swatch),
            )
            .children(wheel.map(|wheel| self.wheel_view(wheel, cx)))
            .into_any_element()
    }

    fn wheel_view(&self, wheel: &Wheel, cx: &Context<Self>) -> Div {
        let (hsv, shape, is_held) = (wheel.hsv, wheel.shape.clone(), wheel.held.is_some());
        let desktop = cx.entity().downgrade();
        let painted = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                shape.set(Shape::new(bounds));
                shape.get().paint(hsv, window);
                if !is_held {
                    return;
                }
                // The pointer may leave the wheel while the button is held.
                let turned = desktop.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = turned.update(cx, |this, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            this.turn_wheel(event.position, window, cx);
                        } else if let Some(wheel) = &mut this.hits.wheel {
                            wheel.held = None;
                        }
                    });
                    cx.stop_propagation();
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = desktop.update(cx, |this, cx| {
                            if let Some(wheel) = &mut this.hits.wheel {
                                wheel.held = None;
                            }
                            cx.notify();
                        });
                    }
                });
            },
        );
        column()
            .items_center()
            .gap_3()
            .pt_1()
            .pb_3()
            .child(
                div()
                    .id("wheel")
                    .size(dp(SIZE))
                    .cursor_crosshair()
                    .child(painted.size_full())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            if let Some(wheel) = &this.hits.wheel {
                                let (part, of) = (wheel.shape.get().part(event.position), wheel.of);
                                let (color, is_own) = this.swatch(of);
                                let before = is_own.then_some(color);
                                if let Some(wheel) = &mut this.hits.wheel {
                                    wheel.held = part.map(|part| (part, before));
                                }
                                this.turn_wheel(event.position, window, cx);
                            }
                            cx.stop_propagation();
                        }),
                    ),
            )
            .child(Input::new(&wheel.text).small().w(dp(110.)))
    }
}

#[cfg(test)]
mod tests {
    use super::{Bounds, Color, Hsv, Part, Shape, point, px, size};

    #[test]
    fn colors_stay_the_same_on_the_wheel() {
        for color in [
            0, 0xff_ffff, 0xff_0099, 0x12_3456, 0x80_8080, 0x00_ff01, 0xc4_7fd4,
        ] {
            assert_eq!(Hsv::of(Color(color)).color(), Color(color), "{color:06x}");
        }
        let red = Hsv::of(Color(0xff_0000));
        assert_eq!((red.h, red.s, red.v), (0., 1., 1.));
    }

    #[test]
    fn a_held_part_follows_the_pointer_anywhere() {
        let bounds = Bounds::new(point(px(10.), px(20.)), size(px(200.), px(200.)));
        let shape = Shape::new(bounds);
        let at = |x: f32, y: f32| point(px(110. + x), px(120. + y));
        assert_eq!(shape.part(at(0., 0.)), Some(Part::Square));
        assert_eq!(shape.part(at(90., 0.)), Some(Part::Ring));
        assert_eq!(shape.part(at(99., 99.)), None);
        let gray = Hsv {
            h: 0.3,
            s: 0.,
            v: 0.5,
        };
        let corner = shape.pick(Part::Square, at(500., -500.), gray);
        assert_eq!((corner.h, corner.s, corner.v), (0.3, 1., 1.));
        let turned = shape.pick(Part::Ring, at(0., 500.), gray);
        assert_eq!((turned.h, turned.v), (0.25, 0.5));
    }
}
