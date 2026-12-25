//! The save file of the open game: which it is, and whether the game writes to
//! another one.
use super::{import::offer_row, *};
use std::time::Duration;
use veyveytool_saves::in_use::{InUse, Written};

/// How often to look which file the game wrote to.
const LOOK: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct GameFile {
    in_use: InUse,
    /// The file the game wrote to after the chosen one.
    elsewhere: Option<Written>,
    /// Files that were said to be the wrong ones.
    hidden: Vec<PathBuf>,
    /// When a save was last loaded.
    pub(super) loaded: Option<SystemTime>,
}

impl Desktop {
    /// Keeps looking which file the open game writes to while saves are shown
    /// or the game is attached.
    pub(super) fn follow_game_file(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(about) = this.update(cx, |this, _| this.file_to_look_at()) else {
                    return;
                };
                if let Some((known, chosen)) = about {
                    let folder = this
                        .update(cx, |this, _| this.mock_folder(known))
                        .unwrap_or_default();
                    let files = cx
                        .background_executor()
                        .spawn(async move {
                            match folder {
                                Some(folder) => known.written_files_in(&folder),
                                None => known.written_files(),
                            }
                        })
                        .await;
                    let looked = this.update(cx, |this, cx| this.looked_at(&chosen, files, cx));
                    if looked.is_err() {
                        return;
                    }
                }
                cx.background_executor().timer(LOOK).await;
            }
        })
        .detach();
    }

    fn file_to_look_at(&self) -> Option<(&'static Known, PathBuf)> {
        let view = &self.saves.view;
        let looked_at = self.saves_shown() || self.snapshot.connection.is_some();
        (looked_at && !self.persistence.quitting)
            .then(|| Some((view.known?, view.save_file.clone()?)))
            .flatten()
    }

    fn mock_folder(&self, known: &Known) -> Option<PathBuf> {
        self.mock.as_ref()?;
        let dir = veyveytool_storage::data_dir().ok()?.join("mock-saves");
        Some(mock_file(&dir, known).parent()?.to_owned())
    }

    fn looked_at(&mut self, chosen: &std::path::Path, files: Vec<Written>, cx: &mut Context<Self>) {
        if self.saves.view.save_file.as_deref() != Some(chosen) {
            // Another one was chosen meanwhile.
            return;
        }
        let file = &mut self.saves.game_file;
        let elsewhere = file.in_use.elsewhere(chosen, files, file.loaded);
        if elsewhere != file.elsewhere {
            file.elsewhere = elsewhere;
            cx.notify();
        }
    }

    pub(super) fn hide_game_file(&mut self, file: PathBuf) {
        self.saves.game_file.hidden.push(file);
    }

    /// Asks to use the file the game writes to, while it's another one.
    pub(super) fn wrong_file_bar(&self, view: &View, cx: &Context<Self>) -> Option<AnyElement> {
        let (file, written) = self.saves.game_file.elsewhere.as_ref()?;
        if self.saves.game_file.hidden.contains(file) || view.save_file.as_ref() == Some(file) {
            return None;
        }
        let game = view.game_row()?;
        let when = written.duration_since(SystemTime::UNIX_EPOCH).ok()?;
        let when = veyveytool_core::events::date(when.as_millis() as i64);
        let detail = format!("{} · {when}", veyveytool_saves::paths::short(file));
        let controls = row()
            .gap_2()
            .child(
                self.button(
                    "saves-use-file",
                    "Use this file",
                    Action::Saves(SavesAction::UseFile(game.id, file.clone())),
                    true,
                    cx,
                )
                .primary()
                .small(),
            )
            .child(self.icon_button(
                "saves-hide-file",
                "close",
                "Keep the other file",
                Action::Saves(SavesAction::HideFile(file.clone())),
                true,
                cx,
            ));
        let question = offer_row(
            "saves-wrong-file",
            format!("{} saves to another file", game.name),
            label(detail).text_color(rgb(MUTED)),
            controls,
        );
        Some(
            question
                .px_4()
                .border_b_1()
                .border_color(rgb(DIVIDER))
                .into_any_element(),
        )
    }

    /// The file saves are loaded into, under the list.
    pub(super) fn game_file_line(&self, view: &View, cx: &Context<Self>) -> Option<AnyElement> {
        let (game, file) = (view.game?, view.save_file.as_ref()?);
        let full = SharedString::from(format!("{} · Click to change it", file.display()));
        let is_there = view.read_only.is_some();
        let name = veyveytool_saves::paths::short(file);
        let name = if is_there {
            name
        } else {
            format!("{name} is missing")
        };
        Some(
            row()
                .id("saves-game-file")
                .flex_shrink_0()
                .h(dp(28.))
                .px_4()
                .gap_2()
                .text_size(dp(12.))
                .text_color(rgb(MUTED))
                .when(!is_there, |line| line.text_color(Theme::global(cx).danger))
                .cursor_pointer()
                .hover(|line| line.text_color(rgb(TEXT)))
                .child(icon("saves").size(dp(14.)))
                .child(label(name).min_w_0().truncate())
                .tooltip(move |window, cx| {
                    gpui::component::tooltip::Tooltip::new(full.clone()).build(window, cx)
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    let choose = SavesAction::ChooseFile(Some(game));
                    this.action(Action::Saves(choose), window, cx);
                }))
                .into_any_element(),
        )
    }
}
