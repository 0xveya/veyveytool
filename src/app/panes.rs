pub(super) mod arrange;
mod browser;
mod combat;
mod controls;
mod drag;
pub(super) mod edit;
pub(super) mod fit;
mod frame;
mod layout;
mod notes;
pub(super) mod numbers;
pub(super) mod pieces;
pub(super) mod presets;
pub(super) mod skin;
mod tiles;
mod tools;
mod windows;

use super::*;
pub(super) use frame::HEADER_HEIGHT;
use frame::PaneFrame;
use gpui::component::ElementExt as _;
use std::{cell::Cell, rc::Rc};
pub(super) use tiles::{Sample, Tile};
use veyveytool_core::game::Command;
use veyveytool_core::{
    custom::Slot,
    layout::Layout,
    workspace::{BrowserPane, ControlPane, TargetPanel, WindowConfig, WindowRecord, map_layout},
};
use widgets::{Selection, kbd};

const PANE_GAP: f32 = 8.;

/// Smallest size a pane may be resized to, so content never wraps per letter.
const MIN_PANE_WIDTH: f32 = 240.;
const MIN_PANE_HEIGHT: f32 = 120.;
/// Height of a pane of which only the header shows.
const FOLDED_HEIGHT: f32 = 34.;

/// Minimum extent of a layout subtree along one axis (`vertical` = heights),
/// keeping its nested split ratios as they are.
fn min_extent<T>(layout: &Layout<T>, vertical: bool) -> f32 {
    match layout {
        Layout::Pane { .. } => {
            if vertical {
                MIN_PANE_HEIGHT
            } else {
                MIN_PANE_WIDTH
            }
        }
        Layout::Split {
            horizontal,
            ratio,
            a,
            b,
        } => {
            let (a, b) = (min_extent(a, vertical), min_extent(b, vertical));
            if *horizontal == vertical {
                let ratio = ratio.clamp(0.05, 0.95);
                (a / ratio).max((b + PANE_GAP) / (1. - ratio))
            } else {
                a.max(b)
            }
        }
    }
}

/// Which pane layout an interaction applies to: a feature's own layout or a
/// user-built workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Scope {
    Feature(FeatureContext),
    Custom(u64),
}
impl Scope {
    fn area_key(self) -> String {
        match self {
            Self::Feature(context) => format!("area-{context:?}"),
            Self::Custom(id) => format!("area-custom-{id}"),
        }
    }
    fn slot_key(self, slot: Slot) -> String {
        match (self, slot.context()) {
            (Self::Feature(context), Some((_, pane))) => format!("pane-{context:?}-{pane:?}"),
            _ => format!("slot-{self:?}-{slot:?}"),
        }
    }
}
/// Where a pane is rendered, which decides its header behaviour.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Host {
    Feature,
    Detached,
    Custom(u64),
}

pub(super) struct Drag {
    scope: Scope,
    pane: Slot,
    label: SharedString,
    position: Point<Pixels>,
    target: Option<(Slot, bool, bool)>,
    origin: Point<Pixels>,
    active: bool,
    layout: Layout<Slot>,
    hitboxes: Vec<(Slot, Bounds<Pixels>)>,
    from: Vec<(Slot, Bounds<Pixels>)>,
    to: Vec<(Slot, Bounds<Pixels>)>,
    changed: std::time::Instant,
    area: Bounds<Pixels>,
    narrow: bool,
}

impl Drag {
    pub(super) fn is_active(&self) -> bool {
        self.active
    }
    fn progress(&self) -> f32 {
        let t = (self.changed.elapsed().as_secs_f32() / 0.14).min(1.);
        1. - (1. - t).powi(3)
    }

    fn geometry(&self) -> Vec<(Slot, Bounds<Pixels>)> {
        let t = self.progress();
        self.to
            .iter()
            .map(|(pane, to)| {
                let from = self
                    .from
                    .iter()
                    .find(|(p, _)| p == pane)
                    .map(|(_, b)| b)
                    .unwrap_or(to);
                (
                    *pane,
                    Bounds {
                        origin: point(
                            from.origin.x + (to.origin.x - from.origin.x) * t,
                            from.origin.y + (to.origin.y - from.origin.y) * t,
                        ),
                        size: size(
                            from.size.width + (to.size.width - from.size.width) * t,
                            from.size.height + (to.size.height - from.size.height) * t,
                        ),
                    },
                )
            })
            .collect()
    }
}

fn pane_rects<T: Copy>(
    layout: &Layout<T>,
    bounds: Bounds<Pixels>,
    output: &mut Vec<(T, Bounds<Pixels>)>,
) {
    match layout {
        Layout::Pane { value } => output.push((*value, bounds)),
        Layout::Split {
            horizontal,
            ratio,
            a,
            b,
        } => {
            let mut first = bounds;
            let mut second = bounds;
            if *horizontal {
                first.size.height = bounds.size.height * *ratio;
                second.origin.y += first.size.height + px(PANE_GAP);
                second.size.height =
                    (bounds.size.height - first.size.height - px(PANE_GAP)).max(px(0.));
            } else {
                first.size.width = bounds.size.width * *ratio;
                second.origin.x += first.size.width + px(PANE_GAP);
                second.size.width =
                    (bounds.size.width - first.size.width - px(PANE_GAP)).max(px(0.));
            }
            pane_rects(a, first, output);
            pane_rects(b, second, output);
        }
    }
}
/// Set the ratio of the split at `path`, keeping both sides above their
/// minimum size.
fn set_ratio<T>(layout: &mut Layout<T>, path: &[bool], horizontal: bool, ratio: f32, total: f32) {
    let mut node = layout;
    for right in path {
        if let Layout::Split { a, b, .. } = node {
            node = if *right { b } else { a };
        }
    }
    if let Layout::Split {
        ratio: current,
        a,
        b,
        ..
    } = node
    {
        let low = min_extent(a, horizontal) / total;
        let high = 1. - (min_extent(b, horizontal) + PANE_GAP) / total;
        *current = if low <= high {
            ratio.clamp(low, high)
        } else {
            ratio.clamp(0.1, 0.9)
        };
    }
}
pub(super) struct Resize {
    scope: Scope,
    path: Vec<bool>,
    bounds: Bounds<Pixels>,
    horizontal: bool,
}
impl Resize {
    pub(super) fn horizontal(&self) -> bool {
        self.horizontal
    }
}
pub(super) struct Detached {
    pub(super) context: FeatureContext,
    pub(super) pane: Pane,
    pub(super) handle: AnyWindowHandle,
    size: Size<Pixels>,
    position: Option<Point<Pixels>>,
}
struct PaneWindow {
    desktop: Entity<Desktop>,
    context: FeatureContext,
    pane: Pane,
    _subscriptions: [Subscription; 3],
}
impl Render for PaneWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.desktop.update(cx, |desktop, cx| {
            desktop.begin_views(window, cx);
            let content = desktop.pane_view(self.context, self.pane, Host::Detached, window, cx);
            div()
                .size_full()
                .bg(BG.rgb())
                .text_color(TEXT.rgb())
                .text_size(px(14.))
                .track_focus(&desktop.ui.focus)
                .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, _, cx| {
                    this.hold_modifiers(event.modifiers, cx);
                }))
                .capture_key_down(cx.listener(Desktop::key))
                .child(column().size_full().child(content))
                // Above the pane: a message shouldn't take a small one's room.
                .children((desktop.status_line(cx)).map(|line| {
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .bg(BG.rgb())
                        .child(line)
                }))
                .children(desktop.palette_view(window, cx))
        })
    }
}

impl Desktop {
    pub(super) fn pane_view(
        &mut self,
        context: FeatureContext,
        pane: Pane,
        host: Host,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let body = match pane {
            Pane::Camera(kind) => self.camera_pane(context, kind, window, cx),
            Pane::Browser(BrowserPane::List) => self.browser_list(context, window, cx),
            Pane::Browser(BrowserPane::Detail) => self.browser_detail(context, window, cx),
            Pane::Browser(BrowserPane::Presets) => self.presets_view(context, window, cx),
            Pane::Browser(BrowserPane::Positions) => self.positions_view(context, window, cx),
            Pane::Control(ControlPane::Target(panel)) => {
                self.target_view(context, panel, window, cx)
            }
            Pane::Control(ControlPane::Tools) => self.tools_view(context, window, cx),
            Pane::Control(ControlPane::Effects) => self.effects_view(context, cx),
            Pane::Control(ControlPane::Log) => self.events_view(context, cx),
            Pane::Control(kind) => {
                let scope = match host {
                    Host::Custom(id) => Scope::Custom(id),
                    Host::Feature | Host::Detached => Scope::Feature(context),
                };
                self.controls_view(context, kind, scope, window, cx)
            }
            Pane::Map(veyveytool_core::workspace::MapPane::Canvas) => div()
                .flex_1()
                .min_h_0()
                .child(self.map_canvas(context, window, cx))
                .into_any_element(),
            Pane::Map(veyveytool_core::workspace::MapPane::Detail) => {
                self.map_detail(context, window, cx)
            }
            #[cfg(feature = "inspector")]
            Pane::Inspector(kind) => {
                self.inspector_pane(context, kind, matches!(host, Host::Feature), window, cx)
            }
            #[cfg(not(feature = "inspector"))]
            Pane::Inspector(_) => muted("Built without the inspector feature.").into_any_element(),
            Pane::Fights(kind) => {
                self.fights_pane(context, kind, host == Host::Feature, window, cx)
            }
            _ => muted("Pane opened in a separate window.").into_any_element(),
        };
        let slot = Slot::pane(context, pane);
        let (named, lead, controls) = match pane {
            Pane::Fights(kind) => {
                let controls = self.fights_controls(kind, cx);
                // Unless the next pane is told otherwise.
                self.fights.set_foldable(false);
                (
                    self.fights_title(kind),
                    self.fights_lead(kind, cx),
                    controls,
                )
            }
            _ => (None, None, None),
        };
        let (scope, title): (Scope, SharedString) = match host {
            Host::Custom(id) => {
                let name = named.unwrap_or_else(|| slot.label());
                let title = if context.game == self.context().game {
                    name
                } else {
                    format!(
                        "{} · {name}",
                        veyveytool_core::custom::game_label(context.game),
                    )
                };
                (Scope::Custom(id), title.into())
            }
            _ => {
                let title = match (pane, context.section) {
                    (Pane::Browser(BrowserPane::List), Section::Travel) => "Places".into(),
                    (Pane::Browser(BrowserPane::List), _) => "Items".into(),
                    #[cfg(feature = "inspector")]
                    _ if host == Host::Feature && self.picks_enemy(context) => "".into(),
                    _ => named.map_or_else(|| pane.label().into(), SharedString::from),
                };
                (Scope::Feature(context), title)
            }
        };
        let frame = PaneFrame {
            scope,
            slot,
            title,
            lead,
            controls,
            focus: Some((context, pane)),
            host,
        };
        self.pane_frame(frame, body, cx)
    }
}
fn meter(name: &str, gauge: &veyveytool_core::target::Gauge, color: u32) -> AnyElement {
    column()
        .gap_2()
        .child(
            row()
                .justify_between()
                .child(label(SharedString::from(name.to_owned())))
                .child(muted(format!(
                    "{:.digits$} / {:.digits$}",
                    gauge.current,
                    gauge.max,
                    digits = gauge.fraction_digits
                ))),
        )
        .child(
            div().h(px(5.)).bg(BORDER.rgb()).rounded_full().child(
                div()
                    .h_full()
                    .w(relative((gauge.current / gauge.max).clamp(0., 1.)))
                    .bg(rgb(color))
                    .rounded_full(),
            ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        Bounds, Layout, PANE_GAP, Pixels, min_extent, pane_rects, point, px, set_ratio, size,
    };

    fn split(horizontal: bool, ratio: f32, a: Layout<char>, b: Layout<char>) -> Layout<char> {
        Layout::Split {
            horizontal,
            ratio,
            a: Box::new(a),
            b: Box::new(b),
        }
    }

    fn pane(value: char) -> Layout<char> {
        Layout::Pane { value }
    }

    fn ratio(layout: &Layout<char>) -> f32 {
        match layout {
            Layout::Split { ratio, .. } => *ratio,
            Layout::Pane { .. } => panic!("not a split"),
        }
    }

    #[test]
    fn panes_fill_the_area_with_a_gap_between_them() {
        let layout = split(
            false,
            0.25,
            pane('a'),
            split(true, 0.5, pane('b'), pane('c')),
        );
        let area = Bounds {
            origin: point(px(10.), px(20.)),
            size: size(px(800.), px(400.)),
        };
        let mut rects = Vec::new();
        pane_rects(&layout, area, &mut rects);
        let rect = |x: f32, y: f32, w: f32, h: f32| -> Bounds<Pixels> {
            Bounds {
                origin: point(px(x), px(y)),
                size: size(px(w), px(h)),
            }
        };
        assert_eq!(
            rects,
            [
                ('a', rect(10., 20., 200., 400.)),
                ('b', rect(218., 20., 592., 200.)),
                ('c', rect(218., 228., 592., 192.)),
            ]
        );
    }

    #[test]
    fn panes_never_get_a_negative_size() {
        let layout = split(false, 1., pane('a'), pane('b'));
        let area = Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(100.), px(100.)),
        };
        let mut rects = Vec::new();
        pane_rects(&layout, area, &mut rects);
        assert_eq!(rects[1].1.size.width, px(0.));
    }

    #[test]
    fn the_least_size_adds_up_only_along_the_split() {
        let beside = split(false, 0.5, pane('a'), pane('b'));
        assert_eq!(min_extent(&beside, false), (240. + PANE_GAP) / 0.5);
        assert_eq!(min_extent(&beside, true), 120.);
        // An uneven split needs room for its small side.
        let uneven = split(true, 0.1, pane('a'), pane('b'));
        assert_eq!(min_extent(&uneven, true), 1200.);
    }

    #[test]
    fn resizing_leaves_room_for_both_sides() {
        let resized = |to, total| {
            let mut layout = split(false, 0.5, pane('a'), pane('b'));
            set_ratio(&mut layout, &[], false, to, total);
            ratio(&layout)
        };
        assert_eq!(resized(0.6, 1000.), 0.6);
        assert_eq!(resized(0., 1000.), 0.24);
        assert_eq!(resized(1., 1000.), 1. - 0.248);
        // Too small for both: anything but the ends.
        assert_eq!(resized(0.5, 300.), 0.5);
        assert_eq!(resized(0., 300.), 0.1);
    }

    #[test]
    fn a_path_leads_to_the_split_that_is_resized() {
        let inner = split(true, 0.5, pane('b'), pane('c'));
        let mut layout = split(false, 0.5, pane('a'), inner);
        set_ratio(&mut layout, &[true], true, 0.7, 1000.);
        assert_eq!(ratio(&layout), 0.5);
        let Layout::Split { b, .. } = &layout else {
            panic!("not a split");
        };
        assert_eq!(ratio(b), 0.7);
    }
}
