//! Height cuts: hide ceilings above and floors below a height to look inside
//! a map, with the bar that shows and nudges them.
use super::*;

/// How far past the map's lowest and highest point a cut may go.
const OVERSHOOT: f32 = 5.0;
/// Room always left between the two cuts.
const MIN_GAP: f32 = 0.5;
/// A cut pushed this far past the map hides nothing and switches off.
const RELEASE: f32 = 2.0;

/// Hides everything above `top` and below `bottom` (game-space heights).
/// Methods take the map's lowest and highest point as `(lo, hi)`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct HeightCuts {
    pub(super) top: Option<f32>,
    pub(super) bottom: Option<f32>,
}

impl HeightCuts {
    pub(super) fn any(self) -> bool {
        self.top.is_some() || self.bottom.is_some()
    }

    pub(super) fn set_top(&mut self, y: f32, (lo, _): (f32, f32)) {
        let min_allowed = self.bottom.map_or(lo - OVERSHOOT, |b| b + MIN_GAP);
        self.top = Some(y.max(min_allowed));
    }

    pub(super) fn set_bottom(&mut self, y: f32, (_, hi): (f32, f32)) {
        let max_allowed = self.top.map_or(hi + OVERSHOOT, |t| t - MIN_GAP);
        self.bottom = Some(y.min(max_allowed));
    }

    /// Moves the ceiling cut, starting from the top of the map.
    pub(super) fn nudge_top(&mut self, delta: f32, (lo, hi): (f32, f32)) {
        let next = (self.top.unwrap_or(hi) + delta).clamp(lo - OVERSHOOT, hi + OVERSHOOT);
        if next >= hi + RELEASE && delta > 0.0 {
            self.top = None;
        } else {
            self.set_top(next, (lo, hi));
        }
    }

    /// Moves the floor cut, starting from the bottom of the map.
    pub(super) fn nudge_bottom(&mut self, delta: f32, (lo, hi): (f32, f32)) {
        let next = (self.bottom.unwrap_or(lo) + delta).clamp(lo - OVERSHOOT, hi + OVERSHOOT);
        if next <= lo - RELEASE && delta < 0.0 {
            self.bottom = None;
        } else {
            self.set_bottom(next, (lo, hi));
        }
    }
}

/// Where a new ceiling cut starts: just over the player's head, else over
/// what the camera looks at, else two thirds up the map.
pub(super) fn first_ceiling(player_y: Option<f32>, camera_y: f32, (lo, hi): (f32, f32)) -> f32 {
    if let Some(y) = player_y {
        return y + 3.0;
    }
    let over_target = camera_y + 3.0;
    if over_target > lo + 1.0 && over_target < hi - 1.0 {
        over_target
    } else {
        lo + (hi - lo) * 0.65
    }
}

/// One button of the cut bar.
struct CutStep {
    id: &'static str,
    glyph: &'static str,
    action: Map3dAction,
    tooltip: &'static str,
}

impl Desktop {
    pub(super) fn map3d_cut_bar(&self, game: Game, cx: &Context<Self>) -> Option<AnyElement> {
        let cuts = self.maps.map3d.cuts;
        if !cuts.any() {
            return None;
        }
        Some(
            row()
                .absolute()
                .bottom_2()
                .right_2()
                .gap_2()
                .items_center()
                .px_2()
                .py_1()
                .rounded(dp(4.))
                .bg(SURFACE.alpha(0xdd))
                .border_1()
                .border_color(BORDER.rgb())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .children(cuts.top.map(|y| {
                    let steps = [
                        CutStep {
                            id: "map3d-cut-top-down",
                            glyph: "−",
                            action: Map3dAction::NudgeCutTop(game, -SLICE_STEP),
                            tooltip: "Lower ceiling cut · [",
                        },
                        CutStep {
                            id: "map3d-cut-top-up",
                            glyph: "+",
                            action: Map3dAction::NudgeCutTop(game, SLICE_STEP),
                            tooltip: "Raise ceiling cut · ]",
                        },
                    ];
                    self.map3d_cut_stepper(format!("Ceiling ≤ {y:.1}m"), steps, cx)
                }))
                .children(cuts.bottom.map(|y| {
                    let steps = [
                        CutStep {
                            id: "map3d-cut-bot-down",
                            glyph: "−",
                            action: Map3dAction::NudgeCutBottom(game, -SLICE_STEP),
                            tooltip: "Lower floor cut · Shift+[",
                        },
                        CutStep {
                            id: "map3d-cut-bot-up",
                            glyph: "+",
                            action: Map3dAction::NudgeCutBottom(game, SLICE_STEP),
                            tooltip: "Raise floor cut · Shift+]",
                        },
                    ];
                    self.map3d_cut_stepper(format!("Floor ≥ {y:.1}m"), steps, cx)
                }))
                .child(
                    self.button(
                        "map3d-cut-reset",
                        "Reset",
                        Action::Map3d(Map3dAction::ResetCuts),
                        true,
                        cx,
                    )
                    .xsmall()
                    .ghost()
                    .tooltip("Clear ceiling and floor cuts · \\"),
                )
                .into_any_element(),
        )
    }

    fn map3d_cut_stepper(&self, text: String, steps: [CutStep; 2], cx: &Context<Self>) -> Div {
        row()
            .gap_1()
            .items_center()
            .child(muted(text).text_size(dp(11.)))
            .children(steps.map(|step| {
                self.button(step.id, step.glyph, Action::Map3d(step.action), true, cx)
                    .xsmall()
                    .ghost()
                    .tooltip(step.tooltip)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::{HeightCuts, first_ceiling};

    const MAP: (f32, f32) = (0.0, 100.0);

    #[test]
    fn a_ceiling_cut_starts_at_the_top_and_switches_off_above_it() {
        let mut cuts = HeightCuts::default();
        cuts.nudge_top(-3.0, MAP);
        assert_eq!(cuts.top, Some(97.0));
        cuts.nudge_top(3.0, MAP);
        assert_eq!(cuts.top, Some(100.0));
        cuts.nudge_top(3.0, MAP);
        assert_eq!(cuts, HeightCuts::default());
    }

    #[test]
    fn a_floor_cut_starts_at_the_bottom_and_switches_off_below_it() {
        let mut cuts = HeightCuts::default();
        cuts.nudge_bottom(12.0, MAP);
        assert_eq!(cuts.bottom, Some(12.0));
        cuts.nudge_bottom(-12.0, MAP);
        assert_eq!(cuts.bottom, Some(0.0));
        cuts.nudge_bottom(-3.0, MAP);
        assert_eq!(cuts, HeightCuts::default());
    }

    #[test]
    fn cuts_never_cross() {
        let mut cuts = HeightCuts {
            top: Some(50.0),
            bottom: Some(48.0),
        };
        cuts.nudge_top(-12.0, MAP);
        assert_eq!(cuts.top, Some(48.5));
        cuts.nudge_bottom(12.0, MAP);
        assert_eq!(cuts.bottom, Some(48.0));
    }

    #[test]
    fn a_new_ceiling_prefers_the_player_then_the_view_then_the_map() {
        assert_eq!(first_ceiling(Some(10.0), 60.0, MAP), 13.0);
        assert_eq!(first_ceiling(None, 60.0, MAP), 63.0);
        assert_eq!(first_ceiling(None, 98.0, MAP), 65.0);
        assert_eq!(first_ceiling(None, -40.0, MAP), 65.0);
    }
}
