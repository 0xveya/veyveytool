//! Which pane shows a 3D view. A game's panes can be open in several windows
//! and more than once in a workspace, but there is one camera and one picture
//! of the 3D map, of the 3D model and of the attack in Boss stats, so one pane
//! at a time has them.
use super::*;
use gpui::WindowId;
use std::collections::HashSet;

/// A kind of view and the game it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Viewport {
    Map(Game),
    #[cfg(feature = "viewer3d")]
    Map3d(Game),
    #[cfg(feature = "viewer3d")]
    Model(Game),
    /// An attack in Boss stats.
    #[cfg(feature = "viewer3d")]
    Attack(Game),
}

/// A pane on screen: the `nth` one with its view in its window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    pub(super) window: WindowId,
    view: Viewport,
    pub(super) nth: usize,
}

/// What one window drew.
#[derive(Default)]
struct Drawn {
    now: Vec<Place>,
    /// In the frame before.
    before: Vec<Place>,
}

#[derive(Default)]
pub(super) struct Viewports {
    windows: HashMap<WindowId, Drawn>,
    #[cfg(feature = "viewer3d")]
    map3d: Option<Place>,
    #[cfg(feature = "viewer3d")]
    model: Option<Place>,
    #[cfg(feature = "viewer3d")]
    attack: Option<Place>,
}

impl Viewports {
    fn begin_frame(&mut self, window: WindowId) {
        let drawn = self.windows.entry(window).or_default();
        drawn.before = std::mem::take(&mut drawn.now);
    }

    /// The place of the next pane with `view` in the frame being drawn.
    fn place(&mut self, window: WindowId, view: Viewport) -> Place {
        let drawn = &mut self.windows.entry(window).or_default().now;
        let nth = drawn.iter().filter(|place| place.view == view).count();
        let place = Place { window, view, nth };
        drawn.push(place);
        place
    }

    #[cfg(feature = "viewer3d")]
    fn holder(&mut self, view: Viewport) -> &mut Option<Place> {
        match view {
            Viewport::Model(_) => &mut self.model,
            Viewport::Attack(_) => &mut self.attack,
            Viewport::Map(_) | Viewport::Map3d(_) => &mut self.map3d,
        }
    }

    #[cfg(feature = "viewer3d")]
    fn drawn_now(&self, place: Place) -> bool {
        (self.windows.get(&place.window)).is_some_and(|drawn| drawn.now.contains(&place))
    }

    /// Whether the pane at `place`, just drawn, has its view. One that wasn't
    /// there a frame ago takes it, unless a pane next to it was first.
    #[cfg(feature = "viewer3d")]
    fn claim(&mut self, place: Place) -> bool {
        let holder = *self.holder(place.view);
        let new =
            !(self.windows.get(&place.window)).is_some_and(|drawn| drawn.before.contains(&place));
        let claimed = match holder {
            None => true,
            Some(holder) if holder == place => true,
            Some(holder) => new && !(holder.window == place.window && self.drawn_now(holder)),
        };
        if claimed {
            *self.holder(place.view) = Some(place);
        }
        claimed
    }

    /// Frees the views of panes that left the window, and of windows that are
    /// closed. Returns whether another pane can have one now.
    fn end_frame(&mut self, window: WindowId, open: impl Fn(WindowId) -> bool) -> bool {
        self.windows.retain(|id, _| *id == window || open(*id));
        #[cfg(feature = "viewer3d")]
        {
            let kept = |place: &Place| {
                let drawn = self.windows.get(&place.window);
                drawn.is_some_and(|drawn| place.window != window || drawn.now.contains(place))
            };
            let mut freed = false;
            for holder in [&mut self.map3d, &mut self.model, &mut self.attack] {
                let still = holder.filter(kept);
                freed |= still != *holder;
                *holder = still;
            }
            freed
        }
        #[cfg(not(feature = "viewer3d"))]
        false
    }
}

impl Desktop {
    /// Starts counting the views in `window`; the end of the frame frees those
    /// it no longer shows.
    pub(super) fn begin_views(&mut self, window: &Window, cx: &mut Context<Self>) {
        let id = window.window_handle().window_id();
        self.panes.views.begin_frame(id);
        #[cfg(feature = "inspector")]
        self.inspector.begin_frame(id);
        #[cfg(feature = "emotes")]
        self.icons.pictures.begin_frame(window.window_handle());
        let this = cx.entity().downgrade();
        cx.defer(move |cx| {
            let open: HashSet<_> = cx.windows().iter().map(|w| w.window_id()).collect();
            let _ = this.update(cx, |this, cx| {
                #[cfg(feature = "emotes")]
                this.icons.pictures.end_frame(&open, cx);
                if this.panes.views.end_frame(id, |id| open.contains(&id)) {
                    cx.notify();
                    cx.refresh_windows();
                }
            });
        });
    }

    pub(super) fn view_place(&mut self, view: Viewport, window: &Window) -> Place {
        let id = window.window_handle().window_id();
        self.panes.views.place(id, view)
    }

    /// What to show instead of a 3D view that another pane has.
    #[cfg(feature = "viewer3d")]
    pub(super) fn claim_view(
        &mut self,
        view: Viewport,
        window: &Window,
        cx: &Context<Self>,
    ) -> Result<(), AnyElement> {
        let place = self.view_place(view, window);
        if self.panes.views.claim(place) {
            return Ok(());
        }
        let what = match view {
            Viewport::Model(_) => "The 3D model",
            Viewport::Attack(_) => "The attack",
            Viewport::Map(_) | Viewport::Map3d(_) => "The 3D map",
        };
        Err(column()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .child(muted(format!("{what} is open in another pane")))
            .child(
                self.button(
                    format!("show-here-{place:?}"),
                    "Show here",
                    Action::ShowHere(place),
                    true,
                    cx,
                )
                .small(),
            )
            .into_any_element())
    }

    /// Gives the pane at `place` its 3D view.
    #[cfg(feature = "viewer3d")]
    pub(super) fn show_here(&mut self, place: Place, cx: &mut Context<Self>) {
        *self.panes.views.holder(place.view) = Some(place);
        cx.notify();
        cx.refresh_windows();
    }
}

#[cfg(all(test, feature = "viewer3d"))]
mod tests {
    use super::{Game, Place, Viewport, Viewports, WindowId};

    const MAP: Viewport = Viewport::Map3d(Game::EldenRing);
    const OTHER: Viewport = Viewport::Map3d(Game::DarkSouls3);

    fn window(id: u64) -> WindowId {
        WindowId::from(id)
    }

    /// Draws a frame of a window and returns which of its panes had the view.
    fn frame(views: &mut Viewports, id: u64, panes: &[Viewport]) -> Vec<bool> {
        views.begin_frame(window(id));
        let had = panes
            .iter()
            .map(|view| {
                let place = views.place(window(id), *view);
                views.claim(place)
            })
            .collect();
        views.end_frame(window(id), |_| true);
        had
    }

    #[test]
    fn a_pane_that_appears_takes_the_view_and_the_other_one_waits() {
        let mut views = Viewports::default();
        assert_eq!(frame(&mut views, 1, &[MAP]), [true]);
        assert_eq!(frame(&mut views, 2, &[MAP]), [true]);
        for _ in 0..3 {
            assert_eq!(frame(&mut views, 1, &[MAP]), [false]);
            assert_eq!(frame(&mut views, 2, &[MAP]), [true]);
        }
        // Another tab in the second window.
        assert!(frame(&mut views, 2, &[]).is_empty());
        assert_eq!(frame(&mut views, 1, &[MAP]), [true]);
    }

    #[test]
    fn panes_side_by_side_keep_the_one_chosen() {
        let mut views = Viewports::default();
        assert_eq!(
            frame(&mut views, 1, &[MAP, MAP, OTHER]),
            [true, false, false]
        );
        let second = Place {
            window: window(1),
            view: MAP,
            nth: 1,
        };
        *views.holder(MAP) = Some(second);
        for _ in 0..3 {
            assert_eq!(
                frame(&mut views, 1, &[MAP, MAP, OTHER]),
                [false, true, false]
            );
        }
    }

    #[test]
    fn another_game_in_the_same_pane_shows_at_once() {
        let mut views = Viewports::default();
        assert_eq!(frame(&mut views, 1, &[MAP]), [true]);
        assert_eq!(frame(&mut views, 1, &[OTHER]), [true]);
    }

    #[test]
    fn a_closed_window_gives_the_view_back() {
        let mut views = Viewports::default();
        frame(&mut views, 1, &[MAP]);
        frame(&mut views, 2, &[MAP]);
        views.begin_frame(window(1));
        let place = views.place(window(1), MAP);
        assert!(!views.claim(place));
        assert!(views.end_frame(window(1), |_| false));
        assert_eq!(frame(&mut views, 1, &[MAP]), [true]);
    }
}
