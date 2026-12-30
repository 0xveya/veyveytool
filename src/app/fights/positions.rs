//! From where the boss begins a combo with an attack.
use super::*;
use gpui::{PathBuilder, canvas};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
use veyveytool_core::fights::{attacks::combos::Combos, behavior::RINGS};
use veyveytool_fights::{
    share::Share,
    side::{SIDES, Side},
};

/// The map of the ground around the boss, and where its rings end.
const MAP: [f32; 2] = [206., 228.];
const ENDS: [f32; 4] = [14., 43., 72., 101.];

fn ring_name(ring: usize) -> String {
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
    /// How often the boss begins with an attack, by where the player is. `None` if that was
    /// never seen.
    pub(super) fn position_map(&self, combos: &Combos, number: i32) -> Option<Div> {
        let positions = combos.positions(number);
        if positions.iter().flatten().all(|share| share.all == 0) {
            return None;
        }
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
        let map = div()
            .relative()
            .w(dp(width))
            .h(dp(height))
            .child(ground)
            .children(shares)
            .children(distances)
            .children(ends);
        Some(map)
    }
}
