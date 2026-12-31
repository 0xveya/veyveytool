//! The game and the app at a glance, whatever screen Home is.
use super::*;
use veyveytool_core::connection::Process;

impl Desktop {
    /// The game with its connection, and an update if there is one.
    pub(super) fn home_status(
        &mut self,
        is_narrow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let game = self.context().game;
        let is_attached = self.snapshot.connection.is_some();
        let is_idle = self.practice.pending.is_none();
        let dot = div()
            .flex_shrink_0()
            .size(dp(8.))
            .rounded_full()
            .bg(if is_attached {
                GOOD.rgb()
            } else {
                BORDER_STRONG.rgb()
            });
        let name = if is_narrow {
            veyveytool_core::custom::game_label(game).to_owned()
        } else {
            game.to_string()
        };
        let update = offered_update(&self.updates).map(|(text, action)| {
            self.button("home-update", text, action, true, cx)
                .small()
                .primary()
        });
        #[cfg(feature = "launch")]
        let controls = self.header_game_controls(game, true, window, cx);
        #[cfg(not(feature = "launch"))]
        let controls = {
            let _ = window;
            if is_attached {
                self.button("home-detach", "Detach", Action::Detach, is_idle, cx)
                    .small()
            } else {
                self.button("home-attach", "Attach", Action::AttachRunning, is_idle, cx)
                    .small()
            }
        };
        row()
            .flex_shrink_0()
            .gap_2()
            .children(update)
            .child(
                Button::new("home-game")
                    .ghost()
                    .small()
                    .disabled(is_attached || !is_idle)
                    .accessibility_label(format!("Game: {game}"))
                    .tooltip(if is_attached {
                        "Detach to switch games"
                    } else {
                        "Switch game"
                    })
                    .child(
                        row()
                            .gap_2()
                            .child(dot)
                            .child(label(name).text_color(TEXT.rgb())),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action(Action::GamePicker, window, cx);
                    })),
            )
            .child(controls)
    }

    /// The processes that a scan found, to choose from.
    pub(in crate::app::views) fn attach_feedback(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let processes = processes_of(&self.snapshot.processes, self.context().game);
        if self.snapshot.connection.is_some() || processes.is_empty() {
            return None;
        }
        let mut view = row()
            .flex_wrap()
            .gap_3()
            .p_3()
            .bg(SURFACE.rgb())
            .border_1()
            .border_color(BORDER.rgb())
            .rounded_md();
        for process in processes {
            view = view.child(self.button(
                format!("process-{}", process.pid),
                process.label.clone(),
                Action::Attach(process.pid),
                self.practice.pending.is_none(),
                cx,
            ));
        }
        Some(view.into_any_element())
    }
}

/// What to do about an update, if there's anything to do.
fn offered_update(updates: &updates::Updates) -> Option<(String, Action)> {
    use veyveytool_update::Status;
    if let Some(version) = &updates.installed {
        return Some((format!("Restart for {version}"), Action::RestartApp));
    }
    if updates.installing || updates.checking {
        return None;
    }
    match &updates.status {
        Some(Ok(Status::Available {
            commit, version, ..
        })) => {
            let short = commit.trim_start_matches('v');
            let name = (version.as_deref()).unwrap_or(short.get(..7).unwrap_or(short));
            let install = Action::InstallUpdate(commit.clone());
            Some((format!("Update to {name}"), install))
        }
        _ => None,
    }
}

/// The running processes that are `game`, which are the ones it can attach to.
pub(in crate::app) fn processes_of(processes: &[Process], game: Game) -> Vec<&Process> {
    processes.iter().filter(|p| p.game == game).collect()
}

#[cfg(test)]
mod tests {
    use super::{Action, Game, Process, offered_update, processes_of, updates::Updates};
    use veyveytool_update::Status;

    #[test]
    fn only_processes_of_the_selected_game_can_be_attached() {
        let process = |pid, game| Process {
            pid,
            game,
            label: format!("process {pid}"),
        };
        let running = [
            process(1, Game::EldenRing),
            process(2, Game::DarkSouls3),
            process(3, Game::EldenRing),
        ];
        let pids = |game| -> Vec<u32> {
            let found = processes_of(&running, game);
            found.into_iter().map(|p| p.pid).collect()
        };
        assert_eq!(pids(Game::EldenRing), [1, 3]);
        assert!(pids(Game::DarkSouls1).is_empty());
    }

    #[test]
    fn an_update_is_only_offered_when_there_is_something_to_do() {
        let mut updates = Updates::default();
        assert!(offered_update(&updates).is_none());
        updates.status = Some(Ok(Status::Available {
            commit: "v0.5.5".into(),
            version: Some("0.5.5".into()),
            changelog: None,
            changes: Vec::new(),
        }));
        let (text, action) = offered_update(&updates).unwrap();
        assert_eq!(text, "Update to 0.5.5");
        assert!(matches!(action, Action::InstallUpdate(commit) if commit == "v0.5.5"));
        updates.installing = true;
        assert!(offered_update(&updates).is_none());
        updates.installed = Some("0.5.5".into());
        let (text, action) = offered_update(&updates).unwrap();
        assert_eq!(text, "Restart for 0.5.5");
        assert!(matches!(action, Action::RestartApp));
    }
}
