//! Loading and importing with global hotkeys, without the app in front.
use super::*;
use veyveytool_core::own;

impl Desktop {
    /// Hotkeys the desktop runs as commands of their own come here.
    pub(in crate::app) fn listen_for_own_hotkeys(&mut self, cx: &mut Context<Self>) {
        let mut calls = self.client.own_calls();
        cx.spawn(async move |this, cx| {
            while let Some(call) = calls.recv().await {
                let done = this.update(cx, |this, cx| {
                    let name = call.command.name;
                    // The demo has no real saves.
                    let is_demo = this.mock.is_some() && name == veyveytool_core::saves::COMMAND;
                    if is_demo || !call.take() {
                        return;
                    }
                    let value = call.value.as_deref();
                    if name == veyveytool_core::hits::COMMAND {
                        let answer = this.quick_hit(call.game, value, cx);
                        let _ = call.reply.try_send(answer);
                    } else if name == own::PANEL.name {
                        let _ = call.reply.try_send(this.switch_panel(value, cx));
                    } else if name == veyveytool_core::fights::hotkey::COMMAND {
                        this.quick_record(value, Some(call.reply), cx);
                    } else {
                        this.quick_save(call.game, value, Some(call.reply), cx);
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
    pub(in crate::app) fn own_hotkey(
        &mut self,
        own: &'static own::Own,
        targets: &[String],
        value: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let game = match self.hotkey_game(targets) {
            Ok(game) => game,
            Err(problem) => return self.saves_notice(problem.into(), true, cx),
        };
        if own.name == veyveytool_core::hits::COMMAND {
            let _ = self.quick_hit(game, value, cx);
        } else if own.name == own::PANEL.name {
            if let Err(problem) = self.switch_panel(value, cx) {
                self.set_status(problem, true);
            }
        } else if own.name == veyveytool_core::fights::hotkey::COMMAND {
            self.quick_record(value, None, cx);
        } else {
            self.quick_save(game, value, None, cx);
        }
    }

    /// Which of its games a hotkey is for now, `None` for the open one.
    fn hotkey_game(&self, targets: &[String]) -> Result<Option<String>, &'static str> {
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
            own::foreground_game()
        } else {
            None
        };
        match own::resolve_target_game(&target_games, &running, foreground) {
            own::TargetGame::Known(game) => Ok(Some(game_id(game).to_owned())),
            own::TargetGame::OpenLibrary => Ok(None),
            own::TargetGame::Ambiguous => Err("Multiple games are running; focus one first"),
            own::TargetGame::NoneRunning => match targets {
                [single] => Ok(Some(single.clone())),
                _ => Err("None of the hotkey's games is running"),
            },
        }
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
        let order_of = |run: &veyveytool_runs::Run| {
            veyveytool_core::saves::order_at(run, self.hits.board.get(&run.key))
        };
        // What's played is what is counted, not what is looked at.
        let played = (action == Quick::Here)
            .then(|| self.run_of(game.as_deref().unwrap_or(self.hits_game())))
            .flatten();
        let order = played.map(order_of).or_else(|| {
            let run = self.open_run().filter(|run| {
                game.is_none() || run.game.is_empty() || game.as_deref() == Some(run.game.as_str())
            })?;
            Some(order_of(run))
        });
        let runs = if action.is_for_run() && order.is_none() {
            self.saves.runs.entries.iter().map(order_of).collect()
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
    pub(in crate::app) fn saves_notice(
        &mut self,
        text: String,
        is_error: bool,
        cx: &mut Context<Self>,
    ) {
        let mut chars = text.chars();
        let text = (chars.next()).map_or(String::new(), |first| {
            first.to_uppercase().chain(chars).collect()
        });
        self.set_status(text.clone(), is_error);
        if self.saves.preferences.on_screen {
            self.show_osd("saves", text, is_error, cx);
        }
        cx.notify();
    }
}
