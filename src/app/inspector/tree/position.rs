//! The circle over the chart: the boss from above and you around it. Drag
//! yourself and the row for that place lights up.
use super::super::*;
use super::{Part, TreeView};
use std::{cell::Cell, rc::Rc};
use veyveytool_inspector::fight::Phase;

const MARGIN: f32 = 18.;
/// An attack's picture in the big circle.
const SPOT: f32 = 36.;
/// Smaller ones show nothing.
const LEAST_SPOT: f32 = 22.;

/// How much of the circle there is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(in crate::app::inspector) enum Shown {
    #[default]
    Small,
    /// With the likeliest attacks in it.
    Big,
    Hidden,
}

impl Shown {
    /// In a chart that is `width` wide.
    fn radius(self, width: f32) -> f32 {
        match self {
            Self::Big => (width * 0.4).clamp(120., 200.),
            _ => (width * 0.11).clamp(56., 92.),
        }
    }

    /// With the words around it.
    pub(super) fn size(self, width: f32) -> f32 {
        2. * (self.radius(width) + MARGIN)
    }
}

/// Where in the circle a distance is. The boss tells some distances apart, and
/// each stretch between two of them gets the same room, however long it is.
struct Scale {
    /// Those distances from 0 on, with the one at the edge.
    cuts: Vec<f32>,
}

impl Scale {
    fn new(phase: Option<&Phase>) -> Self {
        let mut cuts: Vec<f32> = (phase.into_iter())
            .flat_map(|phase| &phase.sides)
            .flat_map(|side| &side.ranges)
            .flat_map(|range| [Some(range.from), range.to])
            .flatten()
            .collect();
        cuts.push(0.);
        cuts.sort_by(f32::total_cmp);
        cuts.dedup();
        let farthest = cuts.last().copied().unwrap_or_default();
        cuts.push((farthest * 1.4).max(6.));
        Self { cuts }
    }

    /// Fraction of the circle's radius at `distance`.
    fn radius(&self, distance: f32) -> f32 {
        let stretches = self.cuts.len() - 1;
        let within = (self.cuts.windows(2).enumerate())
            .find(|(_, cut)| distance < cut[1])
            .map(|(index, cut)| index as f32 + (distance - cut[0]).max(0.) / (cut[1] - cut[0]));
        within.map_or(1., |at| at / stretches as f32)
    }

    fn distance(&self, radius: f32) -> f32 {
        let at = radius.clamp(0., 1.) * (self.cuts.len() - 1) as f32;
        let index = (at as usize).min(self.cuts.len() - 2);
        let (from, to) = (self.cuts[index], self.cuts[index + 1]);
        from + (to - from) * (at - index as f32)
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

/// The rings and slices of a phase around the boss.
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
        fill(outline(PathBuilder::fill(), &circle, middle), SURFACE.rgb());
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
                        BORDER_STRONG.rgb(),
                    );
                }
            }
        }
        let boss = [[0., -9.], [7., 7.], [0., 3.], [-7., 7.]];
        fill(outline(PathBuilder::fill(), &boss, middle), BAD.rgb());
    }
}

impl Desktop {
    /// Puts you where the pointer is on the circle.
    fn stand_at(&mut self, title: Title, pointer: Point<Pixels>, bounds: Bounds<Pixels>) {
        let scale = Scale::new(self.shown_phase(title).as_ref());
        let from_middle = pointer - bounds.center();
        let (angle, out) = polar([f32::from(from_middle.x), f32::from(from_middle.y)]);
        let encounter = &mut self.inspector.encounters[title];
        let edge = f32::from(bounds.size.width / 2. - dp(MARGIN));
        encounter.player.distance = scale.distance(out / edge);
        // Right on the boss there is no direction: keep the last one.
        if out > 2. {
            encounter.player.angle = angle;
        }
        encounter.tree.reveal = true;
    }

    /// The phase the boss is in with the chosen HP, in the part on screen.
    fn shown_phase(&self, title: Title) -> Option<Phase> {
        let encounter = &self.inspector.encounters[title];
        let (_, tree) = encounter.tree.cache.as_ref()?;
        let state = match encounter.tree.part {
            Part::State(index) => index,
            Part::Specials | Part::Follows => 0,
        };
        let phases = &tree.as_ref()?.states.get(state)?.phases;
        let hp = encounter.player.boss_hp;
        phases.iter().find(|phase| phase.contains(hp)).cloned()
    }

    /// The circle in the pane of the selected attack, where it covers nothing:
    /// as big as there is room for until an attack is picked.
    pub(in crate::app::inspector) fn circle_beside(
        &mut self,
        context: FeatureContext,
        title: Title,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let encounter = &self.inspector.encounters[title];
        let is_picked = encounter.playback.animation.is_some() || encounter.tree.focus.is_some();
        if !self.inspector.look.is_by_place()
            || encounter.ai.mode != AiMode::Fight
            || encounter.tree.circle == Shown::Hidden
            || encounter.tree.part == Part::Specials
            || !self.attack_is_beside(title, window)
        {
            return None;
        }
        let data = self.current(title)?;
        let index = encounter.ai.script.min(data.scripts.len().checked_sub(1)?);
        let measured = encounter.tree.beside.clone();
        let script = ScriptRef {
            title,
            data: &data,
            index,
        };
        let script = self.script_with_acts(script)?;
        let (tree, key) = self.fight_tree(context, script, cx)?;
        self.shown_phase(title)?;
        let view = TreeView::new(script, &tree, key, None, self.inspector.pictures);
        let room = f32::from(measured.get()) / 2. - MARGIN;
        let (shown, radius) = match is_picked {
            true => (Shown::Small, 56.),
            false => (Shown::Big, room.clamp(80., 160.)),
        };
        let circle = self.circle(&view, shown, radius, cx);
        let view = cx.entity().downgrade();
        Some(
            row()
                .w_full()
                .flex_shrink_0()
                .justify_center()
                .on_prepaint(move |area, _, cx| {
                    if measured.replace(area.size.width) != area.size.width {
                        // Drawn again once this frame is done.
                        let view = view.clone();
                        cx.defer(move |cx| {
                            let _ = view.update(cx, |_, cx| cx.notify());
                        });
                    }
                })
                .child(circle)
                .into_any_element(),
        )
    }

    /// The circle over a chart that is `width` wide.
    pub(super) fn position_circle(
        &self,
        view: &TreeView<'_>,
        width: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let title = view.script.title;
        let shown = self.inspector.encounters[title].tree.circle;
        let big = shown == Shown::Big;
        let resize = Button::new("circle-size")
            .icon(icon(if big { "fullscreen-exit" } else { "fullscreen" }).size(dp(14.)))
            .tooltip(if big {
                "Smaller"
            } else {
                "Bigger, with attacks"
            })
            .xsmall()
            .ghost()
            .on_click(cx.listener(move |this, _, _, cx| {
                let circle = &mut this.inspector.encounters[title].tree.circle;
                *circle = if big { Shown::Small } else { Shown::Big };
                cx.notify();
            }));
        div()
            .absolute()
            .right_3()
            .bottom_3()
            .rounded_lg()
            .shadow_lg()
            .bg(SURFACE.rgb())
            .occlude()
            .child(self.circle(view, shown, shown.radius(width), cx))
            .child(
                div()
                    .absolute()
                    .top_1()
                    .right_1()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(resize),
            )
            .into_any_element()
    }

    fn circle(
        &self,
        view: &TreeView<'_>,
        shown: Shown,
        radius: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let title = view.script.title;
        let player = &self.inspector.encounters[title].player;
        let phase = self.shown_phase(title);
        let big = shown == Shown::Big;
        let size = 2. * (radius + MARGIN);
        let scale = Scale::new(phase.as_ref());
        let pictures = (phase.iter().filter(|_| big))
            .flat_map(|phase| places(phase, &scale, radius, |act| !view.preview(act).is_empty()))
            .flat_map(|zone| self.zone_pictures(view, &zone, size))
            .collect::<Vec<_>>();
        let you = {
            let [x, y] = offset(player.angle, scale.radius(player.distance) * radius);
            self.standing_mark([size / 2. + x, size / 2. + y])
        };
        // Only those with room for their number.
        let mut last = 0.;
        let cuts = scale.cuts[1..scale.cuts.len() - 1].iter().filter(|cut| {
            let at = scale.radius(**cut) * radius;
            let fits = big && at - last >= 34.;
            if fits {
                last = at;
            }
            fits
        });
        let meters: Vec<Div> = (cuts)
            .map(|cut| {
                muted(format!("{} m", (cut * 10.).round() / 10.))
                    .whitespace_nowrap()
                    .absolute()
                    .left(dp(size / 2. + scale.radius(*cut) * radius - 34.))
                    .top(dp(size / 2. - 7.))
                    .w(dp(32.))
                    .text_right()
                    .text_size(dp(10.))
                    .line_height(dp(14.))
            })
            .collect();
        let picture = Picture {
            scale,
            phase,
            angle: player.angle,
            distance: player.distance,
            accent: ACCENT.get(),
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
            .id(SharedString::from(format!("position-{title:?}")))
            .relative()
            .size(dp(size))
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
                        picture.paint(bounds.center(), f32::from(dp(radius)), window);
                    },
                )
                .absolute()
                .inset_0(),
            )
            .children(pictures)
            .children(meters)
            .child(you)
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
            )
    }

    /// You, on top of the pictures.
    fn standing_mark(&self, [x, y]: [f32; 2]) -> Div {
        const SIZE: f32 = 14.;
        div()
            .absolute()
            .left(dp(x - SIZE / 2.))
            .top(dp(y - SIZE / 2.))
            .size(dp(SIZE))
            .rounded_full()
            .border_2()
            .border_color(TEXT.rgb())
            .bg(ATTACK.rgb())
    }

    /// The likeliest attacks of a zone, beside each other around its middle.
    fn zone_pictures(&self, view: &TreeView<'_>, zone: &Zone, size: f32) -> Vec<AnyElement> {
        let ScriptRef { title, data, .. } = view.script;
        let Zone {
            at: [x, y], spot, ..
        } = *zone;
        let left = size / 2. + x - zone.acts.len() as f32 * spot / 2.;
        (zone.acts.iter().enumerate())
            .map(|(index, act)| {
                let preview = view.preview(*act);
                let picture = div()
                    .absolute()
                    .left(dp(left + index as f32 * spot))
                    .top(dp(size / 2. + y - spot / 2.))
                    .size(dp(spot));
                #[cfg(feature = "viewer3d")]
                let picture = picture.child(
                    self.act_preview(title, data, &preview, "")
                        .size_full()
                        .bg(gpui::transparent_black()),
                );
                #[cfg(not(feature = "viewer3d"))]
                let _ = (title, data, preview);
                picture.into_any_element()
            })
            .collect()
    }
}

/// The likeliest attacks of one zone of the circle.
struct Zone {
    /// Their middle, from the boss.
    at: [f32; 2],
    acts: Vec<u32>,
    /// How big each is.
    spot: f32,
}

/// What each zone shows: as many of the likeliest attacks as there is room
/// for, without those that have no picture.
fn places(phase: &Phase, scale: &Scale, radius: f32, pictured: impl Fn(u32) -> bool) -> Vec<Zone> {
    let mut out = Vec::new();
    for side in &phase.sides {
        for range in &side.ranges {
            let near = scale.radius(range.from) * radius;
            let far = range.to.map_or(radius, |to| scale.radius(to) * radius);
            // The boss is in the middle.
            let near = near.max(10.);
            let spot = (far - near).min(SPOT);
            if spot < LEAST_SPOT {
                continue;
            }
            let out_at = (near + far) / 2.;
            let mut acts: Vec<_> = (range.acts.iter())
                .filter(|(act, _)| pictured(*act))
                .copied()
                .collect();
            acts.sort_by(|(_, a), (_, b)| b.total_cmp(a));
            for (from, to) in &side.spans {
                let turn = match (to - from).rem_euclid(360.) {
                    0. => 360.,
                    turn => turn,
                };
                let angle = if turn >= 359. { 0. } else { from + turn / 2. };
                // What fits between the edges of the zone.
                let wide = 2. * out_at * (turn.min(120.) / 2.).to_radians().sin();
                // Beside the boss, that is from one ring to the next.
                let (sin, cos) = angle.to_radians().sin_cos();
                let wide = wide * cos.abs() + (far - near) * sin.abs();
                let room = ((wide / spot + 0.01) as usize).min(3);
                let acts: Vec<u32> = acts.iter().take(room).map(|(act, _)| *act).collect();
                if !acts.is_empty() {
                    let at = offset(angle, out_at);
                    out.push(Zone { at, acts, spot });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Phase, Scale, offset, places, polar, slice};
    use veyveytool_inspector::fight::{Range, Side};

    #[test]
    fn pointing_at_a_place_gives_that_place_back() {
        for angle in [0., 45., 90., 200., 315.] {
            let (back, out) = polar(offset(angle, 40.));
            assert!((back - angle).abs() < 0.01, "{angle}: {back}");
            assert!((out - 40.).abs() < 0.01);
        }
        // The front is up, and right is right.
        assert!(offset(0., 1.)[1] < 0. && offset(90., 1.)[0] > 0.);
        let scale = Scale {
            cuts: vec![0., 2., 10., 20.],
        };
        assert!((scale.radius(6.) - 0.5).abs() < 0.01);
        for distance in [0., 1.5, 5., 20.] {
            assert!((scale.distance(scale.radius(distance)) - distance).abs() < 0.01);
        }
        assert_eq!(scale.radius(50.), 1.);
    }

    #[test]
    fn zones_show_the_likeliest_attacks_that_fit() {
        let range = |from, to| Range {
            from,
            to,
            acts: vec![(1, 0.1), (2, 0.5), (3, 0.2), (4, 0.2)],
            none: 0.,
            idle: None,
        };
        let phase = Phase {
            hp_from: 0.,
            hp_to: 1.,
            first: vec![],
            sides: vec![Side {
                spans: vec![(315., 45.)],
                ranges: vec![
                    range(0., Some(10.)),
                    range(10., Some(10.2)),
                    range(10.2, None),
                ],
            }],
        };
        let scale = Scale::new(Some(&phase));
        let found = places(&phase, &scale, 200., |act| act != 4);
        assert_eq!(found.len(), 3, "even the thin zone has room");
        assert_eq!(found[2].acts, [2, 3, 1]);
        assert!(found.iter().all(|zone| zone.at[1] < 0.), "in front");
        assert!(places(&phase, &scale, 40., |_| true).is_empty());
    }

    #[test]
    fn slices_may_go_through_the_front() {
        let front = slice((315., 45.), (10., 20.));
        assert!(front.iter().all(|[_, y]| *y < 0.));
        let whole = slice((0., 360.), (0., 20.));
        assert!(whole.iter().any(|[_, y]| *y > 19.));
    }
}
