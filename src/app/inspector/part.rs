//! Panes drawn as views of their own. While an attack plays, the 3D view and
//! the timeline ask for the next frame themselves, and the rest of the window
//! stays as it was drawn: building all of it for each frame took 20 to 50 ms.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Part {
    /// The chart, the attacks or the script; whether it is in its tab.
    Fight(FeatureContext, bool),
    Attack(FeatureContext),
    #[cfg(feature = "viewer3d")]
    Model,
}

pub(super) struct PartView {
    desktop: WeakEntity<Desktop>,
    part: Part,
    title: Title,
}

/// The parts on screen, by window.
pub(super) type Parts = Vec<((Part, Title, gpui::WindowId), Entity<PartView>)>;

impl Render for PartView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (part, title) = (self.part, self.title);
        let drawn = self.desktop.update(cx, |desktop, cx| match part {
            Part::Fight(context, in_tab) => desktop.ai_view(context, title, in_tab, window, cx),
            Part::Attack(context) => desktop.timeline_view(context, title, window, cx),
            #[cfg(feature = "viewer3d")]
            Part::Model => desktop.model_view(title, window, cx),
        });
        // As in the pane itself, whose room it fills.
        column().size_full().children(drawn.ok())
    }
}

/// Draws the parts again whenever the app says that something changed.
pub(in crate::app) fn redraw_parts_with(cx: &mut Context<Desktop>) {
    let app = cx.entity();
    cx.observe(&app, |desktop, _, cx| {
        let parts = desktop.inspector.parts.iter();
        let views: Vec<_> = parts.map(|(_, view)| view.entity_id()).collect();
        for view in views {
            App::notify(cx, view);
        }
    })
    .detach();
}

/// Filling its pane whatever is in it, so that a change inside moves nothing
/// outside.
fn shown(view: Entity<PartView>) -> AnyElement {
    let fill = gpui::StyleRefinement::default().size_full();
    view.cached(fill).into_any_element()
}

impl Desktop {
    /// Whether `window` shows the chart of the fight with the selected attack
    /// beside it.
    pub(super) fn attack_is_beside(&self, title: Title, window: &Window) -> bool {
        let id = window.window_handle().window_id();
        let shows = |wanted: fn(&Part) -> bool| {
            let mut drawn = self.inspector.drawn.iter();
            drawn.any(|(part, of, window)| wanted(part) && *of == title && *window == id)
        };
        shows(|part| matches!(part, Part::Fight(..)))
            && shows(|part| matches!(part, Part::Attack(_)))
    }

    /// `part` in this window, the same view as long as the pane is open.
    pub(super) fn part(
        &mut self,
        part: Part,
        title: Title,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = window.window_handle().window_id();
        self.inspector.drawn.push((part, title, id));
        let known = (self.inspector.parts.iter())
            .find(|(view, _)| *view == (part, title, id))
            .map(|(_, view)| view.clone());
        if let Some(view) = known {
            return shown(view);
        }
        let desktop = cx.entity().downgrade();
        let view = cx.new(|_| PartView {
            desktop,
            part,
            title,
        });
        // Those of closed windows go when another one is needed.
        let open: Vec<_> = cx
            .windows()
            .iter()
            .map(|window| window.window_id())
            .collect();
        self.inspector
            .parts
            .retain(|((_, _, window), _)| *window == id || open.contains(window));
        self.inspector.parts.push(((part, title, id), view.clone()));
        shown(view)
    }
}
