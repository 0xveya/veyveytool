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

/// How tall a pane is.
#[derive(Clone, Copy)]
struct Need {
    height: f32,
    /// Its contents were measured, so more room is of no use to it.
    known: bool,
}

/// What a pane needs to be of use while its contents aren't measured.
fn least(pane: Option<Pane>) -> f32 {
    use veyveytool_core::workspace::{CameraPane, FightsPane, InspectorPane};
    match pane {
        Some(Pane::Inspector(InspectorPane::Ai) | Pane::Map(_)) => 440.,
        Some(Pane::Inspector(InspectorPane::Model) | Pane::Browser(BrowserPane::List)) => 320.,
        Some(Pane::Inspector(InspectorPane::Animations) | Pane::Browser(_)) => 260.,
        Some(Pane::Camera(CameraPane::Controls)) => 620.,
        Some(Pane::Camera(CameraPane::Bindings)) => 380.,
        None => 320.,
        Some(Pane::Fights(FightsPane::Attempts)) => 260.,
        Some(Pane::Fights(_)) => 440.,
        _ => 150.,
    }
}

/// A window that is too narrow for the panes of a page beside each other.
const NARROW: f32 = 1000.;
/// Panes beside each other are this wide at least.
const COLUMN: f32 = 260.;
/// The sidebar and the air beside it.
const SIDEBAR: f32 = 260.;

/// How wide and tall the contents of a pane were when last drawn. The tallest
/// counts, so nothing jumps about while a filter or the target changes, until
/// panes are measured anew.
pub(in crate::app) type Measured = Rc<Cell<(Size<Pixels>, u32)>>;

/// Measured while its width changed.
const UNSETTLED: u32 = u32::MAX;

/// What's known of a pane that was just drawn. Its contents are laid out for
/// the width it had before, so their height only counts from the next time on.
fn settle(
    (was, then): (Size<Pixels>, u32),
    mut now: Size<Pixels>,
    measure: u32,
) -> (Size<Pixels>, u32) {
    if was.width != now.width {
        return (now, UNSETTLED);
    }
    if then == measure {
        now.height = now.height.max(was.height);
    }
    (now, measure)
}

/// What all panes of a layout need to be shown whole.
fn needed<T: Copy>(layout: &Layout<T>, gap: f32, need: &impl Fn(T) -> Need) -> Need {
    match layout {
        Layout::Pane { value } => need(*value),
        Layout::Split {
            horizontal, a, b, ..
        } => {
            let (a, b) = (needed(a, gap, need), needed(b, gap, need));
            Need {
                height: if *horizontal {
                    a.height + gap + b.height
                } else {
                    a.height.max(b.height)
                },
                known: a.known && b.known,
            }
        }
    }
}

/// Gives every pane that sits on another one the height it needs. With
/// `share`, panes that aren't measured share the room by what they need too.
fn fit<T: Copy>(
    layout: Layout<T>,
    room: f32,
    gap: f32,
    share: bool,
    need: &impl Fn(T) -> Need,
) -> Layout<T> {
    let Layout::Split {
        horizontal,
        ratio,
        a,
        b,
    } = layout
    else {
        return layout;
    };
    let (mut above, mut below) = (room, room);
    let mut ratio = ratio;
    if horizontal {
        let (first, second) = (needed(&a, gap, need), needed(&b, gap, need));
        let (free, all) = (room - gap, first.height + second.height);
        if room > 1. && (first.known || share) {
            let height = if first.known && all <= free {
                first.height
            } else {
                first.height * free / all
            };
            ratio = (height / room).clamp(0.02, 0.98);
        }
        above = room * ratio;
        below = room - above - gap;
    }
    Layout::Split {
        horizontal,
        ratio,
        a: Box::new(fit(*a, above, gap, share, need)),
        b: Box::new(fit(*b, below, gap, share, need)),
    }
}

/// A layout as it is shown, and how tall it is if that's more than the window
/// has room for.
pub(super) struct Fitted {
    pub layout: Layout<Slot>,
    pub scrolls: Option<f32>,
}

/// The width panes have in a narrow window.
pub(super) fn narrow(window: &Window) -> Option<f32> {
    let width = scale::units(window.viewport_size().width);
    (width < NARROW).then_some((width - SIDEBAR).max(COLUMN))
}

/// Panes below each other that have no room beside each other.
pub(super) fn in_columns(layout: &Layout<Slot>, width: f32) -> Layout<Slot> {
    layout.fit_width(width, COLUMN)
}

impl Desktop {
    /// The panes of a page or a workspace as they are shown.
    pub(super) fn fitted(&self, scope: Scope, layout: Layout<Slot>, narrow: Option<f32>) -> Fitted {
        let as_is = |layout| Fitted {
            layout,
            scrolls: None,
        };
        // In a narrow window, no heights somebody chose for a wide one.
        let page = match scope {
            Scope::Feature(context) => !self.panes.pages.page(context).sized,
            Scope::Custom(_) => false,
        };
        if !page && narrow.is_none() {
            return as_is(layout);
        }
        let layout = narrow.map_or(layout.clone(), |width| in_columns(&layout, width));
        let room = (self.ui.bounds.get(&scope.area_key()))
            .map_or(0., |area| f32::from(area.get().size.height));
        let factor = scale::factor();
        let arranging = self.panes.arranging;
        let need = |slot: Slot| {
            let measured = slot.context().and_then(|(context, pane)| {
                let height = f32::from(self.ui.contents.get(&(context, pane))?.get().0.height);
                (height > 0.).then_some(height + around(pane, arranging) * factor)
            });
            Need {
                height: measured
                    .unwrap_or_else(|| least(slot.context().map(|(_, pane)| pane)) * factor),
                known: measured.is_some(),
            }
        };
        let gap = PANE_GAP * factor;
        let controls = (layout.values().iter())
            .all(|slot| matches!(slot.context(), Some((_, Pane::Control(_)))));
        let whole = needed(&layout, gap, &need).height.ceil();
        let scrolls =
            (room > 1. && whole > room && (controls || narrow.is_some())).then_some(whole);
        Fitted {
            layout: fit(
                layout,
                scrolls.unwrap_or(room),
                gap,
                narrow.is_some(),
                &need,
            ),
            scrolls,
        }
    }

    /// The panes of a page as they are shown in a wide window.
    pub(super) fn fitted_layout(&mut self, context: FeatureContext) -> Option<Layout<Slot>> {
        let layout = self.workspace.ensure(context).layout.clone()?;
        let layout = map_layout(layout, |pane| Slot::pane(context, pane));
        Some(self.fitted(Scope::Feature(context), layout, None).layout)
    }

    /// Heights stay as they are shown from here on, as one of them changes.
    pub(super) fn keep_fitted(&mut self, context: FeatureContext) {
        if !self.panes.pages.page(context).sized {
            let layout = (self.fitted_layout(context)).map(|layout| {
                map_layout(layout, |slot| {
                    slot.context()
                        .map_or(Pane::Control(ControlPane::Empty), |(_, pane)| pane)
                })
            });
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
            let (was, then) = known.get();
            let now = settle((was, then), bounds.size, measure);
            if now != (was, then) {
                known.set(now);
                window.on_next_frame(|window, _| window.refresh());
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Layout, Need, fit, needed, px, settle, size};

    fn pane(value: u8) -> Layout<u8> {
        Layout::Pane { value }
    }

    fn split(horizontal: bool, a: Layout<u8>, b: Layout<u8>) -> Layout<u8> {
        Layout::Split {
            horizontal,
            ratio: 0.5,
            a: Box::new(a),
            b: Box::new(b),
        }
    }

    #[test]
    fn heights_from_before_a_new_width_are_forgotten() {
        let of = |width: u32, height: u32| size(px(width as f32), px(height as f32));
        let known = settle((of(250, 700), 4), of(380, 700), 4);
        let known = settle(known, of(380, 400), 4);
        assert_eq!(known, (of(380, 400), 4));
        // The tallest counts as long as the width stays.
        assert_eq!(settle(known, of(380, 300), 4), known);
        assert_eq!(settle(known, of(380, 300), 5), (of(380, 300), 5));
    }

    /// The first pane needs 300, the second 200, and others nobody knows.
    fn need(pane: u8) -> Need {
        let (height, known) = match pane {
            1 => (300., true),
            2 => (200., true),
            _ => (150., false),
        };
        Need { height, known }
    }

    fn heights(layout: &Layout<u8>, room: f32) -> Vec<f32> {
        match layout {
            Layout::Pane { .. } => vec![room.round()],
            Layout::Split {
                horizontal,
                ratio,
                a,
                b,
            } => {
                let (above, below) = if *horizontal {
                    (room * ratio, room * (1. - ratio) - 8.)
                } else {
                    (room, room)
                };
                let mut all = heights(a, above);
                all.extend(heights(b, below));
                all
            }
        }
    }

    #[test]
    fn panes_are_as_tall_as_their_contents_and_the_last_has_the_rest() {
        let layout = split(true, pane(1), split(true, pane(2), pane(3)));
        let layout = fit(layout, 1000., 8., false, &need);
        assert_eq!(heights(&layout, 1000.), [300., 200., 484.]);
    }

    #[test]
    fn columns_below_each_other_are_as_tall_as_what_they_need() {
        let columns = split(false, pane(1), pane(2));
        let layout = split(true, columns, split(true, pane(2), pane(3)));
        let whole = needed(&layout, 8., &need).height;
        assert_eq!(whole, 300. + 8. + 200. + 8. + 150.);
        let layout = fit(layout, whole, 8., true, &need);
        assert_eq!(heights(&layout, whole), [300., 300., 200., 150.]);
    }

    #[test]
    fn panes_nobody_measured_keep_their_share_unless_told() {
        let layout = split(true, pane(3), pane(1));
        assert!(fit(layout.clone(), 1000., 8., false, &need) == layout);
        let shared = fit(layout, 908., 8., true, &need);
        assert_eq!(heights(&shared, 908.), [300., 600.]);
    }
}
