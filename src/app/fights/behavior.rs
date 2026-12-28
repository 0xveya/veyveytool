//! What a boss does after an attack, and from where it uses it.
use super::*;
use gpui::{PathBuilder, canvas, component::ElementExt as _};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
use veyveytool_core::fights::{
    attacks::{Attack, Attacks},
    behavior::{Followed, RINGS, Why},
};
use veyveytool_fights::{
    share::{FEWEST, Share},
    side::{SIDES, Side},
};

/// How many of the acts that come next are listed. The rest are added up.
const LISTED: usize = 5;
/// The map of the ground around the boss, and where its rings end.
const MAP: [f32; 2] = [206., 228.];
const ENDS: [f32; 4] = [14., 43., 72., 101.];
/// Where there is this much room, the map is beside the list.
const BESIDE: f32 = 420.;

fn why_name(why: Why) -> String {
    match why {
        Why::Drank => "After you drank".into(),
        Why::Behind => "From behind".into(),
        Why::Ring(ring) => format!("From {}", ring_name(ring)),
    }
}

pub(super) fn ring_name(ring: usize) -> String {
    match (ring.checked_sub(1).map(|ring| RINGS[ring]), RINGS.get(ring)) {
        (None, Some(end)) => format!("closer than {end} m"),
        (Some(begin), Some(end)) => format!("{begin} to {end} m"),
        (Some(begin), None) => format!("over {begin} m"),
        (None, None) => String::new(),
    }
}

pub(super) fn side_name(side: Side) -> &'static str {
    match side {
        Side::Front => "In front",
        Side::Right => "To the right",
        Side::Behind => "Behind",
        Side::Left => "To the left",
    }
}

/// Clockwise from straight ahead.
fn turned(side: Side) -> f32 {
    side as usize as f32 * FRAC_PI_2
}

impl Desktop {
    pub(super) fn behavior_view(
        &mut self,
        context: FeatureContext,
        list: &Attacks,
        attack: &Attack,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if attack.uses.is_empty() {
            let nothing = muted("Nothing recorded yet").px_3().pt_1();
            return nothing.into_any_element();
        }
        let bounds = self
            .ui
            .bounds
            .entry("fights-behavior".into())
            .or_default()
            .clone();
        let beside = scale::units(bounds.get().size.width) >= BESIDE;
        let next = self.next_attacks(context, list, attack, cx);
        let map = self.position_map(list, attack);
        let forced = Some(attack.forced()).filter(|forced| *forced > 0);
        let forced = forced
            .map(|forced| muted(format!("Picked by a practice tool: {forced}")).text_size(dp(12.)));
        div()
            .id("fights-behavior")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .on_prepaint(move |now, window, _| {
                if bounds.replace(now).size.width != now.size.width {
                    window.request_animation_frame();
                }
            })
            .child(
                column()
                    .px_3()
                    .pb_3()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .gap_4()
                            .when(!beside, |s| s.flex_col())
                            .child(next.when(beside, |s| s.flex_1().min_w_0()))
                            .child(map),
                    )
                    .children(forced),
            )
            .into_any_element()
    }

    /// The attacks that come after the shown uses.
    fn next_attacks(
        &self,
        context: FeatureContext,
        list: &Attacks,
        attack: &Attack,
        cx: &Context<Self>,
    ) -> Div {
        let followed = attack.followed(self.fights.shown_uses(attack));
        let all = followed.first().map_or(0, |one| one.share.all);
        let title = row()
            .gap(dp(6.))
            .pb_1()
            .child(caption("Next attack"))
            .child(muted(format!("of {all}")).text_size(dp(12.5)));
        if all < FEWEST {
            return column()
                .child(title)
                .child(muted("Too few to tell").text_size(dp(13.)));
        }
        let names = self.act_names(context, list.param);
        let most = followed[0].share.some as f32;
        let line = |one: &Followed| {
            let act = one.act;
            let name = names(act);
            let animation = list
                .met
                .iter()
                .find(|other| other.act == act)
                .and_then(|other| Some(*other.versions.first()?.attacks.last()?));
            let picture = self.attack_picture(context, list.param, animation, None);
            let Share { some, all } = one.share;
            let why = one.why.map(|(why, share)| {
                row()
                    .ml(dp(44.))
                    .mb(dp(6.))
                    .px_2()
                    .h(dp(24.))
                    .rounded(dp(4.))
                    .bg(SURFACE.rgb())
                    .text_size(dp(12.))
                    .child(muted(why_name(why)).flex_1().truncate())
                    .child(
                        label(format!("{} of {}", share.some, share.all))
                            .flex_shrink_0()
                            .text_color(WARNING.rgb()),
                    )
            });
            column()
                .id(("next", usize::from(act)))
                .role(Role::Button)
                .aria_label(format!("{name}, {some} of {all}"))
                .w_full()
                .border_b_1()
                .border_color(DIVIDER.rgb())
                .cursor_pointer()
                .hover(|s| s.bg(HOVER.rgb()))
                .child(
                    row()
                        .h(dp(36.))
                        .gap_2()
                        .children(picture.map(|picture| picture.w(dp(36.)).h(dp(27.))))
                        .child(label(name).flex_1().text_size(dp(13.)).truncate())
                        .child(
                            div()
                                .flex_shrink_0()
                                .w(dp(46.))
                                .h(dp(4.))
                                .rounded_full()
                                .bg(HOVER.rgb())
                                .child(
                                    div()
                                        .h_full()
                                        .w(gpui::relative(some as f32 / most))
                                        .rounded_full()
                                        .bg(MUTED.rgb()),
                                ),
                        )
                        .child(
                            label(attempts::percent(some as f32 / all as f32))
                                .w(dp(34.))
                                .flex_shrink_0()
                                .text_right()
                                .text_size(dp(13.)),
                        ),
                )
                .children(why)
                .tooltip(move |window, cx| {
                    let about = format!("{some} of {all}");
                    gpui::component::tooltip::Tooltip::new(about).build(window, cx)
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.action(Action::Fights(Edit::Attack(act)), window, cx);
                }))
        };
        let lines: Vec<_> = followed.iter().take(LISTED).map(line).collect();
        let others = &followed[followed.len().min(LISTED)..];
        let others = (!others.is_empty()).then(|| {
            let some: usize = others.iter().map(|one| one.share.some).sum();
            let name = match others.len() {
                1 => "1 other attack".into(),
                count => format!("{count} other attacks"),
            };
            muted(format!("{name}, {some} of {all}"))
                .pt_2()
                .text_size(dp(12.))
        });
        column().child(title).children(lines).children(others)
    }

    /// How often the boss picks the attack, by where the player is.
    fn position_map(&self, list: &Attacks, attack: &Attack) -> Div {
        let positions = list.positions(attack.act);
        let known = positions.iter().flatten().filter_map(|share| share.share());
        let most = known.fold(0.05, f32::max);
        let accent = ACCENT.get();
        let areas: Vec<(Side, usize, Share)> = SIDES
            .into_iter()
            .zip(positions)
            .flat_map(|(side, rings)| {
                let rings = rings.into_iter().enumerate();
                rings.map(move |(ring, share)| (side, ring, share))
            })
            .collect();
        let [width, height] = MAP;
        let place = move |away: f32, angle: f32| {
            let (across, ahead) = angle.sin_cos();
            (width / 2. + away * across, height / 2. - away * ahead)
        };
        let painted = areas.clone();
        let ground = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let at = |away: f32, angle: f32| {
                    let (x, y) = place(away, angle);
                    bounds.origin + gpui::point(dp(x), dp(y))
                };
                for (side, ring, share) in &painted {
                    // Dark lines stay between the areas.
                    let (near, far) = (ENDS[*ring] + 0.75, ENDS[ring + 1] - 0.75);
                    let turn = |away: f32, step: usize| {
                        const STEPS: usize = 24;
                        let half = FRAC_PI_4 - 0.75 / away;
                        let part = step as f32 / STEPS as f32;
                        at(away, turned(*side) - half + 2. * half * part)
                    };
                    let mut path = PathBuilder::fill();
                    path.move_to(turn(near, 0));
                    for step in 1..=24 {
                        path.line_to(turn(near, step));
                    }
                    for step in (0..=24).rev() {
                        path.line_to(turn(far, step));
                    }
                    path.close();
                    let strength = share
                        .share()
                        .map_or(0.03, |share| 0.05 + share / most * 0.42);
                    let color = (accent << 8) | (strength * 255.) as u32;
                    if let Ok(path) = path.build() {
                        window.paint_path(path, rgba(color));
                    }
                }
                // The boss, facing up.
                let mut path = PathBuilder::fill();
                path.move_to(at(8., 0.));
                path.line_to(at(9., 2.4));
                path.line_to(at(9., -2.4));
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, TEXT.rgb());
                }
            },
        )
        .absolute()
        .size_full();
        let words = |(x, y): (f32, f32), width: f32, height: f32| {
            div()
                .absolute()
                .left(dp(x - width / 2.))
                .top(dp(y - height / 2.))
                .w(dp(width))
                .h(dp(height))
                .flex()
                .items_center()
                .justify_center()
                .text_size(dp(11.5))
                .whitespace_nowrap()
        };
        let shares = areas.into_iter().map(|(side, ring, share)| {
            let away = f32::midpoint(ENDS[ring], ENDS[ring + 1]);
            let known = share.share();
            let about = SharedString::from(format!(
                "{}, {}: {} of {}",
                side_name(side),
                ring_name(ring),
                share.some,
                share.all
            ));
            words(place(away, turned(side)), 28., 24.)
                .id(about.clone())
                .text_color(rgb(if known.is_some() {
                    TEXT.get()
                } else {
                    FAINT.get()
                }))
                .child(known.map_or("–".into(), attempts::percent))
                .tooltip(move |window, cx| {
                    gpui::component::tooltip::Tooltip::new(about.clone()).build(window, cx)
                })
        });
        let distances = RINGS.into_iter().zip(&ENDS[1..]).map(|(metres, end)| {
            words(place(*end, FRAC_PI_4), 28., 15.)
                .rounded(dp(4.))
                .bg(BG.rgb())
                .text_color(MUTED.rgb())
                .text_size(dp(11.))
                .child(format!("{metres} m"))
        });
        let ends = [("Front", 6.), ("Behind", height - 6.)].map(|(name, y)| {
            words((width / 2., y), 60., 12.)
                .text_color(MUTED.rgb())
                .text_size(dp(11.))
                .child(name)
        });
        column()
            .flex_shrink_0()
            .child(caption("How often by position").pb_1())
            .child(
                div()
                    .relative()
                    .w(dp(width))
                    .h(dp(height))
                    .child(ground)
                    .children(shares)
                    .children(distances)
                    .children(ends),
            )
    }
}

fn caption(text: &'static str) -> Div {
    label(text)
        .text_size(dp(12.5))
        .font_weight(FontWeight::SEMIBOLD)
}
