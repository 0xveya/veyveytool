//! What's active in the attached game and where its viewers are open.
use super::*;
use veyveytool_core::{
    game_panel::Line,
    hits::Counting,
    practice_status,
    workspace::{ControlPane, InspectorPane, TargetPanel},
};
use veyveytool_status_code::{Status, Visibility};

/// The panes that tell the player something live. Notes, models or a list of
/// animations help as little as a wiki page does.
fn viewer(pane: Pane) -> Option<&'static str> {
    Some(match pane {
        Pane::Control(ControlPane::Target(target)) => match target {
            TargetPanel::Overview => "Boss stats",
            TargetPanel::Poise => "Poise viewer",
            TargetPanel::Activity => "Target activity",
            TargetPanel::Resistances => "Resistances",
        },
        Pane::Control(ControlPane::Log) => "Event log",
        Pane::Inspector(InspectorPane::Ai) => "AI viewer",
        Pane::Inspector(InspectorPane::Enemies) => "Enemy viewer",
        Pane::Camera(_) => "Camera",
        Pane::Fights(_) => "Fights",
        Pane::Map(_) => "Map",
        _ => return None,
    })
}

impl Desktop {
    pub(in crate::app) fn observe_panel_window(desktop: gpui::WeakEntity<Self>, window: &Window) {
        window
            .observe_window_visibility(move |_, window, cx| {
                let _ = desktop.update(cx, |this, cx| {
                    let id = window.window_handle().window_id();
                    if window.is_visible() {
                        this.game_panel.hidden.remove(&id);
                    } else {
                        this.game_panel.hidden.insert(id);
                    }
                    this.fill_panel(cx);
                });
            })
            .detach();
    }

    fn viewers(&self, game: Game, status: &mut Status) {
        let visibility = |id, viewed| {
            if self.game_panel.hidden.contains(&id) {
                Visibility::Minimized
            } else if viewed {
                Visibility::Viewed
            } else {
                Visibility::Background
            }
        };
        let main = self.ui.main_window.window_id();
        let location = self.workspace.location;
        let custom = self
            .workspaces
            .open
            .and_then(|id| self.workspaces.store.get(id));
        for feature in &self.workspace.features {
            if feature.context.game != game {
                continue;
            }
            let viewed = custom.is_none()
                && location.tab == Tab::Practice
                && feature.context == location.context;
            if let Some(layout) = &feature.layout {
                for name in layout.values().into_iter().filter_map(viewer) {
                    status.viewer(name, visibility(main, viewed));
                }
            }
        }
        if let Some(layout) = custom.and_then(|workspace| workspace.layout.as_ref()) {
            for slot in layout.values() {
                if let Some((context, pane)) = slot.context()
                    && context.game == game
                    && let Some(name) = viewer(pane)
                {
                    status.viewer(name, visibility(main, true));
                }
            }
        }
        for detached in &self.panes.detached {
            if detached.context.game == game
                && let Some(name) = viewer(detached.pane)
            {
                status.viewer(name, visibility(detached.handle.window_id(), true));
            }
        }
    }

    /// A line for each viewer that's open and each change that's on, and the
    /// code for all of it.
    pub(super) fn practice_status(&self, game: Game) -> (Vec<Line>, String) {
        let mut status = Status::default();
        self.viewers(game, &mut status);
        let snapshot = &self.snapshot;
        let mut changes = practice_status::switches(game, &snapshot.values, &mut status);
        let mut flag = |on: bool, key: &str, label: &str| {
            if on && status.enable(key) {
                changes.push(Line::new(label, ""));
            }
        };
        if let Some(camera) = &snapshot.camera
            && camera.game == game
        {
            let c = &camera.controls;
            flag(camera.enabled, "free-camera", "Free camera");
            flag(c.paused, "camera-pause", "Paused");
            flag(!c.hud, "camera-hud-hidden", "HUD hidden");
            flag(c.stealth, "camera-stealth", "Camera stealth");
            flag(c.model_hidden, "camera-player-hidden", "Player hidden");
            flag(c.noclip, "camera-noclip", "Camera no clip");
            flag(c.speed_enabled, "camera-speed", "Camera speed override");
            flag(c.sun.is_some(), "camera-sun", "Sun override");
        }
        if game == Game::DarkSouls1 && snapshot.player_loaded {
            flag(
                snapshot.ds1_settings.heal_over_time,
                "heal-over-time",
                "Heal over time",
            );
            flag(
                snapshot.ds1_settings.visible_dark_areas,
                "visible-dark-areas",
                "Visible dark areas",
            );
            let target = snapshot.target.as_ref();
            flag(
                target.is_some_and(|target| target.repeating_act.is_some()),
                "target-repeat-last-action",
                "Target · Repeat act",
            );
        }
        flag(snapshot.fights.is_on(), "record-fights", "Recording fights");
        flag(
            matches!(snapshot.hits.counting, Counting::On),
            "count-hits",
            "Counting hits",
        );
        flag(snapshot.logging, "start-event-logger", "Event logger");
        let viewers = status.entries();
        let mut lines: Vec<_> = viewers
            .filter_map(|(name, state)| Some(Line::new(name, state?.label())))
            .collect();
        lines.extend(changes);
        let code = (!lines.is_empty()).then(|| status.encode(game_id(game)));
        (lines, code.flatten().unwrap_or_default())
    }
}
