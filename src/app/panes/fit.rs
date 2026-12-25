//! Panes of a page are as tall as what is in them, until you size them
//! yourself.
use super::*;

/// The header above what a pane shows and the air below it.
fn around(pane: Pane, arranging: bool) -> f32 {
    match pane {
        // Its header only shows while the layout is edited.
        Pane::Control(ControlPane::Actions) if !arranging => 8.,
        Pane::Control(ControlPane::Target(_)) => 44.,
        _ => 32.,
    }
}

/// What a pane below keeps, however much is above it.
const LEAST: f32 = 150.;

/// How wide and tall the contents of a pane were when last drawn. The tallest
/// counts, so nothing jumps about while a filter or the target changes, until
/// panes are measured anew.
pub(in crate::app) type Measured = Rc<Cell<(Size<Pixels>, u32)>>;

/// Gives every pane that sits on another one the height it needs. `height`
/// tells what a pane needs, if that's known.
fn fit(
    layout: Layout<Pane>,
    room: f32,
    gap: f32,
    height: &impl Fn(Pane) -> Option<f32>,
) -> Layout<Pane> {
    let Layout::Split {
        horizontal,
        ratio,
        a,
        b,
    } = layout
    else {
        return layout;
    };
    if !horizontal {
        return Layout::Split {
            horizontal,
            ratio,
            a: Box::new(fit(*a, room, gap, height)),
            b: Box::new(fit(*b, room, gap, height)),
        };
    }
    let needed = match &*a {
        Layout::Pane { value } => height(*value),
        Layout::Split { .. } => None,
    };
    let ratio = needed.filter(|_| room > 1.).map_or(ratio, |needed| {
        let below: f32 = (b.values().into_iter())
            .map(|pane| height(pane).unwrap_or(LEAST).min(LEAST))
            .sum::<f32>()
            .max(LEAST.min(room / 2.));
        let free = room - gap;
        // Too much for the room: the lower panes scroll, and if that's not
        // enough everyone gives up a part.
        let share = if needed + below > free {
            needed * free / (needed + below)
        } else {
            needed
        };
        (share / room).clamp(0.02, 0.98)
    });
    let below = room * (1. - ratio) - gap;
    Layout::Split {
        horizontal,
        ratio,
        a,
        b: Box::new(fit(*b, below, gap, height)),
    }
}

impl Desktop {
    /// The panes of a page as they are shown.
    pub(super) fn fitted_layout(&mut self, context: FeatureContext) -> Option<Layout<Pane>> {
        let layout = self.workspace.ensure(context).layout.clone()?;
        if self.panes.pages.page(context).sized {
            return Some(layout);
        }
        let area = (self.ui.bounds.get(&Scope::Feature(context).area_key()))
            .map_or(0., |area| f32::from(area.get().size.height));
        let contents = &self.ui.contents;
        let arranging = self.panes.arranging;
        Some(fit(layout, area, PANE_GAP * scale::factor(), &|pane| {
            let height = f32::from(contents.get(&(context, pane))?.get().0.height);
            (height > 0.).then_some(height + around(pane, arranging) * scale::factor())
        }))
    }

    /// Heights stay as they are shown from here on, as one of them changes.
    pub(super) fn keep_fitted(&mut self, context: FeatureContext) {
        if !self.panes.pages.page(context).sized {
            let layout = self.fitted_layout(context);
            self.workspace.ensure(context).layout = layout;
            (self.panes.pages).edit(context, |page| page.sized = true);
            self.mark_unsaved(super::super::saver::SaveTarget::Pages);
        }
    }

    /// Notes how tall the contents of a pane are.
    pub(super) fn measured(
        &mut self,
        context: FeatureContext,
        kind: ControlPane,
        contents: Div,
    ) -> Div {
        let pane = Pane::Control(kind);
        let measure = self.ui.measure;
        let known = (self.ui.contents.entry((context, pane)).or_default()).clone();
        contents.on_prepaint(move |bounds, window, _| {
            let ((was, then), mut now) = (known.get(), bounds.size);
            if was.width == now.width && then == measure {
                now.height = now.height.max(was.height);
            }
            if (now, measure) != (was, then) {
                known.set((now, measure));
                window.on_next_frame(|window, _| window.refresh());
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{ControlPane, LEAST, Layout, Pane, fit};

    const STATS: Pane = Pane::Control(ControlPane::Stats);
    const VALUES: Pane = Pane::Control(ControlPane::Values);
    const EFFECTS: Pane = Pane::Control(ControlPane::Effects);

    fn stack(panes: &[Pane]) -> Layout<Pane> {
        match panes {
            [value] => Layout::Pane { value: *value },
            [value, below @ ..] => Layout::Split {
                horizontal: true,
                ratio: 0.5,
                a: Box::new(Layout::Pane { value: *value }),
                b: Box::new(stack(below)),
            },
            [] => panic!("no panes"),
        }
    }

    fn heights(layout: &Layout<Pane>, room: f32) -> Vec<f32> {
        match layout {
            Layout::Pane { .. } => vec![room],
            Layout::Split { ratio, a, b, .. } => {
                let mut all = heights(a, room * ratio);
                all.extend(heights(b, room * (1. - ratio) - 8.));
                all
            }
        }
    }

    #[test]
    fn panes_are_as_tall_as_their_contents_and_the_last_has_the_rest() {
        let known = |pane| match pane {
            STATS => Some(300.),
            VALUES => Some(200.),
            _ => None,
        };
        let layout = fit(stack(&[STATS, VALUES, EFFECTS]), 1000., 8., &known);
        let heights = heights(&layout, 1000.);
        assert!((heights[0] - 300.).abs() < 0.1, "{heights:?}");
        assert!((heights[1] - 200.).abs() < 0.1, "{heights:?}");
        assert!((heights[2] - 484.).abs() < 0.1, "{heights:?}");
    }

    #[test]
    fn in_a_low_window_all_of_them_give_up_a_part() {
        let known = |pane| (pane == STATS).then_some(600.);
        let layout = fit(stack(&[STATS, EFFECTS]), 400., 8., &known);
        let heights = heights(&layout, 400.);
        assert!(heights[0] > 250. && heights[1] > LEAST / 2., "{heights:?}");
    }

    #[test]
    fn unknown_heights_and_panes_beside_each_other_stay() {
        let layout = fit(stack(&[STATS, VALUES]), 1000., 8., &|_| None);
        assert!(layout == stack(&[STATS, VALUES]));
    }
}
