//! Loading and importing with global hotkeys, without the app in front.
use super::*;

impl Desktop {
    /// Hotkeys the desktop runs as commands of their own come here.
    pub(in crate::app) fn listen_for_save_hotkeys(&mut self, cx: &mut Context<Self>) {
        // The demo has no real saves.
        if self.mock.is_some() {
            return;
        }
        let mut calls = self.client.saves_calls();
        cx.spawn(async move |this, cx| {
            while let Some(call) = calls.recv().await {
                let done = this.update(cx, |this, cx| {
                    if call.take() {
                        this.quick_save(call.game, call.value.as_deref(), Some(call.reply), cx);
                    }
                });
                if done.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// A hotkey this window caught by itself.
    pub(in crate::app) fn saves_hotkey(
        &mut self,
        targets: &[String],
        value: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let target_games: Vec<Game> = LINK_GAMES
            .into_iter()
            .filter(|game| targets.iter().any(|target| target == game_id(*game)))
            .collect();
        let running: Vec<Game> = self
            .snapshot
            .processes
            .iter()
            .map(|process| process.game)
            .collect();
        let foreground = if running.len() > 1 {
            veyveytool_core::saves::foreground_game()
        } else {
            None
        };
        let game = match veyveytool_core::saves::resolve_target_game(
            &target_games,
            &running,
            foreground,
        ) {
            veyveytool_core::saves::TargetGame::Known(game) => Some(game_id(game).to_owned()),
            veyveytool_core::saves::TargetGame::OpenLibrary => None,
            veyveytool_core::saves::TargetGame::Ambiguous => {
                return self.saves_notice(
                    "Multiple games are running; focus one first".into(),
                    true,
                    cx,
                );
            }
            veyveytool_core::saves::TargetGame::NoneRunning => {
                if let [single] = targets {
                    Some(single.clone())
                } else {
                    return self.saves_notice(
                        "None of the hotkey's games is running".into(),
                        true,
                        cx,
                    );
                }
            }
        };
        self.quick_save(game, value, None, cx);
    }

    /// Do what a hotkey is for, in this game or else the open one.
    fn quick_save(
        &mut self,
        game: Option<String>,
        value: Option<&str>,
        reply: Option<std::sync::mpsc::SyncSender<veyveytool_saves::Answer>>,
        cx: &mut Context<Self>,
    ) {
        use veyveytool_saves::quick::Quick;
        let action = match Quick::parse(value.unwrap_or_default()) {
            Ok(action) => action,
            Err(error) => {
                let text = format!("{error:#}");
                if let Some(reply) = reply {
                    let _ = reply.try_send(Err(text.clone()));
                }
                return self.saves_notice(text, true, cx);
            }
        };
        self.start_saves(cx);
        let describe = if action == Quick::Import {
            let attached = (self.snapshot.game)
                .filter(|_| self.snapshot.connection.is_some())
                .filter(|attached| match &game {
                    Some(game) => game == game_id(*attached),
                    None => self.saves_game() == Some(*attached),
                });
            self.describe_game(attached, true, cx)
        } else {
            Default::default()
        };
        let order = self
            .open_run()
            .filter(|run| {
                game.is_none() || run.game.is_empty() || game.as_deref() == Some(run.game.as_str())
            })
            .map(veyveytool_core::saves::order);
        let runs = if matches!(action, Quick::Split(_)) && order.is_none() {
            self.saves
                .runs
                .entries
                .iter()
                .map(veyveytool_core::saves::order)
                .collect()
        } else {
            Vec::new()
        };
        self.saves.send(veyveytool_saves::Request::Quick {
            game,
            action,
            describe,
            order,
            runs,
            reply,
        });
    }

    /// Say what a hotkey did, also to someone who only sees the game.
    pub(super) fn saves_notice(&mut self, text: String, is_error: bool, cx: &mut Context<Self>) {
        let mut chars = text.chars();
        let text = (chars.next()).map_or(String::new(), |first| {
            first.to_uppercase().chain(chars).collect()
        });
        self.set_status(text.clone(), is_error);
        if self.saves.preferences.on_screen {
            self.show_osd(text, is_error, cx);
        }
        cx.notify();
    }
}
