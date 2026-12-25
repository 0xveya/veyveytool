//! The circle over the chart: the boss from above and you around it. Drag
//! yourself and the row for that place lights up.
use super::super::*;
use std::{cell::Cell, rc::Rc};
use veyveytool_inspector::fight::Phase;

const RADIUS: f32 = 92.;
const MARGIN: f32 = 18.;
const SIZE: f32 = 2. * (RADIUS + MARGIN);
const RING: u32 = 0x3f3f46;

/// Meters from the boss to the edge. Close distances get more room than far
/// ones, since that's where most of the differences are.
#[derive(Clone, Copy)]
struct Scale {
    edge: f32,
}

impl Scale {
    fn new(phase: Option<&Phase>) -> Self {
        let farthest = phase
            .into_iter()
            .flat_map(|phase| &phase.sides)
            .flat_map(|side| &side.ranges)
            .map(|range| range.to.unwrap_or(range.from))
            .fold(0., f32::max);
        Self {
            edge: (farthest * 1.4).clamp(6., 30.),
        }
    }

    /// Fraction of the circle's radius at `distance`.
    fn radius(self, distance: f32) -> f32 {
        (distance.max(0.) / self.edge).sqrt().min(1.)
    }

    fn distance(self, radius: f32) -> f32 {
        radius.clamp(0., 1.).powi(2) * self.edge
    }
}

/// Right and down from the middle, for degrees clockwise from the front.
fn offset(angle: f32, radius: f32) -> [f32; 2] {
    let (sin, cos) = angle.to_radians().sin_cos();
    [radius * sin, -radius * cos]
}

/// Degrees clockwise from the front, and how far out, for an offset.
fn polar([x, y]: [f32; 2]) -> (f32, f32) {
    (x.atan2(-y).to_degrees().rem_euclid(360.), x.hypot(y))
}

/// A slice of the circle between two radii, as a closed outline.
fn slice((from, to): (f32, f32), (near, far): (f32, f32)) -> Vec<[f32; 2]> {
    let turn = match (to - from).rem_euclid(360.) {
        0. => 360.,
        turn => turn,
    };
    let steps = (turn / 4.).ceil().max(1.) as usize;
    let angle = |step: usize| from + turn * step as f32 / steps as f32;
    let outer = (0..=steps).map(|step| offset(angle(step), far));
    let inner = (0..=steps).rev().map(|step| offset(angle(step), near));
    outer.chain(inner).collect()
}

fn outline(mut path: PathBuilder, points: &[[f32; 2]], middle: Point<Pixels>) -> PathBuilder {
    for (index, [x, y]) in points.iter().enumerate() {
        let at = middle + point(px(*x), px(*y));
        if index == 0 {
            path.move_to(at);
        } else {
            path.line_to(at);
        }
    }
    path.close();
    path
}

/// The rings and slices of a phase around the boss, and you in it.
struct Picture {
    phase: Option<Phase>,
    scale: Scale,
    angle: f32,
    distance: f32,
    accent: u32,
}

impl Picture {
    fn paint(&self, middle: Point<Pixels>, radius: f32, window: &mut Window) {
        let at = |distance| self.scale.radius(distance) * radius;
        let mut fill = |path: PathBuilder, color: Rgba| {
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        };
        let circle = slice((0., 360.), (0., radius));
        fill(outline(PathBuilder::fill(), &circle, middle), rgb(0x141417));
        for side in self.phase.iter().flat_map(|phase| &phase.sides) {
            for range in &side.ranges {
                let radii = (at(range.from), range.to.map_or(radius, at));
                let here = side.contains(self.angle) && range.contains(self.distance);
                for span in &side.spans {
                    let points = slice(*span, radii);
                    if here {
                        fill(
                            outline(PathBuilder::fill(), &points, middle),
                            rgba((self.accent << 8) | 0x55),
                        );
                    }
                    fill(
                        outline(PathBuilder::stroke(px(1.)), &points, middle),
                        rgb(RING),
                    );
                }
            }
        }
        let boss = [[0., -9.], [7., 7.], [0., 3.], [-7., 7.]];
        fill(outline(PathBuilder::fill(), &boss, middle), rgb(NO));
        let [x, y] = offset(self.angle, at(self.distance));
        let you = middle + point(px(x), px(y));
        for (radius, color) in [(7., TEXT), (5.5, ATTACK)] {
            fill(
                outline(PathBuilder::fill(), &slice((0., 360.), (0., radius)), you),
                rgb(color),
            );
        }
    }
}

impl Desktop {
    /// Puts you where the pointer is on the circle.
    fn stand_at(&mut self, title: Title, pointer: Point<Pixels>, bounds: Bounds<Pixels>) {
        let scale = Scale::new(self.shown_phase(title).as_ref());
        let from_middle = pointer - bounds.center();
        let (angle, out) = polar([f32::from(from_middle.x), f32::from(from_middle.y)]);
        let edge = f32::from(dp(RADIUS));
        let encounter = &mut self.inspector.encounters[title];
        encounter.player.distance = scale.distance(out / edge);
        // Right on the boss there is no direction: keep the last one.
        if out > 2. {
            encounter.player.angle = angle;
        }
        encounter.tree.reveal = true;
    }

    /// The phase the boss is in with the chosen HP, as in the usual fight.
    fn shown_phase(&self, title: Title) -> Option<Phase> {
        let encounter = &self.inspector.encounters[title];
        let (_, tree) = encounter.tree.cache.as_ref()?;
        let phases = &tree.as_ref()?.states.first()?.phases;
        let hp = encounter.player.boss_hp;
        phases.iter().find(|phase| phase.contains(hp)).cloned()
    }

    pub(super) fn position_circle(&self, title: Title, cx: &Context<Self>) -> AnyElement {
        let player = &self.inspector.encounters[title].player;
        let phase = self.shown_phase(title);
        let picture = Picture {
            scale: Scale::new(phase.as_ref()),
            phase,
            angle: player.angle,
            distance: player.distance,
            accent: self.ui.appearance.accent(),
        };
        let bounds = Rc::new(Cell::new(Bounds::default()));
        let (painted, pressed, moved) = (bounds.clone(), bounds.clone(), bounds);
        let distance = player.distance;
        let name = |text: &'static str| {
            muted(text)
                .absolute()
                .text_size(dp(11.))
                .line_height(dp(14.))
        };
        div()
            .absolute()
            .right_3()
            .bottom_3()
            .rounded_lg()
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(SURFACE))
            .occlude()
            .child(
                div()
                    .id(SharedString::from(format!("position-{title:?}")))
                    .relative()
                    .size(dp(SIZE))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                            this.inspector.encounters[title].tree.standing = true;
                            this.stand_at(title, e.position, pressed.get());
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                        // Not when the chart is dragged past the circle.
                        let standing = &mut this.inspector.encounters[title].tree.standing;
                        *standing &= e.pressed_button == Some(MouseButton::Left);
                        if *standing {
                            this.stand_at(title, e.position, moved.get());
                            cx.notify();
                        }
                    }))
                    .child(
                        canvas(
                            move |bounds, _, _| painted.set(bounds),
                            move |bounds, (), window, _| {
                                picture.paint(bounds.center(), f32::from(dp(RADIUS)), window);
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .child(name("Front").top(dp(2.)).left_0().w_full().text_center())
                    .child(
                        name("Behind")
                            .bottom(dp(2.))
                            .left_0()
                            .w_full()
                            .text_center(),
                    )
                    .child(
                        label(format!("{distance:.1} m"))
                            .absolute()
                            .right_2()
                            .bottom(dp(2.))
                            .text_size(dp(11.))
                            .line_height(dp(14.)),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Scale, offset, polar, slice};

    #[test]
    fn pointing_at_a_place_gives_that_place_back() {
        for angle in [0., 45., 90., 200., 315.] {
            let (back, out) = polar(offset(angle, 40.));
            assert!((back - angle).abs() < 0.01, "{angle}: {back}");
            assert!((out - 40.).abs() < 0.01);
        }
        // The front is up, and right is right.
        assert!(offset(0., 1.)[1] < 0. && offset(90., 1.)[0] > 0.);
        let scale = Scale { edge: 20. };
        for distance in [0., 1.5, 5., 20.] {
            assert!((scale.distance(scale.radius(distance)) - distance).abs() < 0.01);
        }
        assert_eq!(scale.radius(50.), 1.);
    }

    #[test]
    fn slices_may_go_through_the_front() {
        let front = slice((315., 45.), (10., 20.));
        assert!(front.iter().all(|[_, y]| *y < 0.));
        let whole = slice((0., 360.), (0., 20.));
        assert!(whole.iter().any(|[_, y]| *y > 19.));
    }
}
