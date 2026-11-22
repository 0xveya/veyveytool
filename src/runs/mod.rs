mod store;

use iced::{
    Element, Fill,
    widget::{button, column, pick_list, row, rule, text, text_input},
};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use store::{Action, Snapshot};

const GAMES: [&str; 7] = [
    "Demon's Souls",
    "Dark Souls 1",
    "Dark Souls 2",
    "Dark Souls 3",
    "Bloodborne",
    "Sekiro",
    "Elden Ring",
];

#[derive(Clone, Debug)]
pub enum Message {
    Path(String),
    Open,
    Refresh,
    RunName(String),
    Game(&'static str),
    SplitName(String),
    SaveName(String),
    FindSave(String),
    Apply(Action),
    Confirm(Action),
    Cancel,
}

#[derive(Default)]
pub struct Runs {
    path: String,
    opened_path: Option<PathBuf>,
    db: Option<Connection>,
    state: Snapshot,
    run_name: String,
    game: Option<&'static str>,
    split_name: String,
    save_name: String,
    confirm: Option<Action>,
    status: String,
}

impl Runs {
    pub fn enter(&mut self) {
        if self.db.is_some() {
            self.apply(Action::Read);
        } else if self.path.is_empty() {
            match store::default_path() {
                Ok((path, create)) => {
                    self.path = path.display().to_string();
                    self.open(path, create);
                }
                Err(error) => self.status = error.to_string(),
            }
        }
    }

    pub fn update(&mut self, message: Message) {
        match message {
            Message::Path(path) => self.path = path,
            Message::Open => self.open(PathBuf::from(&self.path), false),
            Message::Refresh => self.apply(Action::Read),
            Message::RunName(name) => self.run_name = name,
            Message::Game(game) => self.game = Some(game),
            Message::SplitName(name) => self.split_name = name,
            Message::SaveName(name) => self.save_name = name,
            Message::Apply(action) => self.apply(action),
            Message::Confirm(action) => self.confirm = Some(action),
            Message::Cancel => self.confirm = None,
            Message::FindSave(_) => {}
        }
    }

    fn open(&mut self, path: PathBuf, create: bool) {
        let result = (|| {
            let mut db = store::open(&path, create)?;
            let state = store::apply(&mut db, Action::Read)?;
            Ok::<_, anyhow::Error>((db, state))
        })();
        match result {
            Ok((db, state)) => {
                self.opened_path = Some(path);
                self.db = Some(db);
                self.set_state(state);
            }
            Err(error) => self.status = format!("{error:#}"),
        }
    }

    fn apply(&mut self, action: Action) {
        self.confirm = None;
        if let Some(db) = &mut self.db {
            let added_run = matches!(action, Action::AddRun { .. });
            let added_split = matches!(action, Action::AddSplit { .. });
            match store::apply(db, action) {
                Ok(state) => {
                    if added_run {
                        self.run_name.clear();
                    }
                    if added_split {
                        self.split_name.clear();
                    }
                    self.set_state(state);
                }
                Err(error) => self.status = format!("{error:#}"),
            }
        }
    }

    fn set_state(&mut self, state: Snapshot) {
        self.state = state;
        self.save_name = self
            .active_split()
            .and_then(|split| split.save.clone())
            .unwrap_or_default();
        self.confirm = None;
        self.status.clear();
    }

    fn active_split(&self) -> Option<&store::Split> {
        let index = self.state.active.as_ref()?.active_split?;
        self.state.splits.iter().find(|split| split.index == index)
    }

    pub fn view(&self) -> Element<'_, Message> {
        let mut view = column![
            row![
                text_input("Path to Ermokie app.db", &self.path)
                    .on_input(Message::Path)
                    .on_submit(Message::Open),
                button("Open database")
                    .on_press_maybe((!self.path.trim().is_empty()).then_some(Message::Open)),
                button("Refresh").on_press_maybe(self.db.is_some().then_some(Message::Refresh)),
            ]
            .spacing(8)
        ]
        .spacing(14);

        if let Some(path) = &self.opened_path {
            view = view.push(text(format!("Open · {}", path.display())).size(14));
        }
        if !self.status.is_empty() {
            view = view.push(text(&self.status).size(14));
        }
        if self.db.is_none() {
            return view.into();
        }

        view = view.push(
            row![
                text_input("Run name", &self.run_name).on_input(Message::RunName),
                pick_list(GAMES.as_slice(), self.game, Message::Game)
                    .placeholder("Game (optional)"),
                button("Add run").on_press_maybe((!self.run_name.trim().is_empty()).then(|| {
                    Message::Apply(Action::AddRun {
                        name: self.run_name.clone(),
                        game: self.game.map(str::to_owned),
                    })
                })),
            ]
            .spacing(8),
        );
        view = view.push(
            pick_list(
                self.state.runs.as_slice(),
                self.state.active.as_ref(),
                |run| Message::Apply(Action::SelectRun(run.id)),
            )
            .placeholder("Choose run"),
        );

        let Some(run) = &self.state.active else {
            return view.into();
        };
        let hits: i64 = self.state.splits.iter().map(|split| split.hits).sum();
        view = view.push(rule::horizontal(1)).push(
            row![
                text(format!("Attempt {} · {hits} hits", run.attempts)).width(Fill),
                button("Save as PB…").on_press_maybe(
                    (!self.state.splits.is_empty())
                        .then_some(Message::Confirm(Action::SavePb(run.id)))
                ),
                button("New attempt…").on_press(Message::Confirm(Action::NewAttempt(run.id))),
            ]
            .spacing(8)
            .align_y(iced::Center),
        );
        if let Some(action) = &self.confirm {
            let label = match action {
                Action::SavePb(_) => "Replace the personal best with the current hit counts?",
                _ => "Reset the hits for this run and return to the first split?",
            };
            view = view.push(
                row![
                    text(label).size(14).width(Fill),
                    button("Confirm").on_press(Message::Apply(action.clone())),
                    button("Cancel").on_press(Message::Cancel),
                ]
                .spacing(8)
                .align_y(iced::Center),
            );
        }
        view = view.push(
            row![
                text_input("Split name", &self.split_name).on_input(Message::SplitName),
                button("Add split").on_press_maybe((!self.split_name.trim().is_empty()).then(
                    || Message::Apply(Action::AddSplit {
                        run: run.id,
                        name: self.split_name.clone(),
                    })
                )),
            ]
            .spacing(8),
        );
        for split in &self.state.splits {
            let active = run.active_split == Some(split.index);
            view = view.push(
                row![
                    button(text(&split.name).size(15))
                        .width(Fill)
                        .style(if active {
                            button::secondary
                        } else {
                            button::text
                        })
                        .on_press(Message::Apply(Action::SelectSplit {
                            run: run.id,
                            index: split.index
                        })),
                    text(format!("{} hits · PB {}", split.hits, split.pb)).size(14),
                    button("− Hit").on_press_maybe((split.hits > 0).then_some(Message::Apply(
                        Action::Hit {
                            split: split.id,
                            delta: -1
                        }
                    ))),
                    button("+ Hit").on_press(Message::Apply(Action::Hit {
                        split: split.id,
                        delta: 1
                    })),
                ]
                .spacing(8)
                .align_y(iced::Center),
            );
        }
        if let Some(split) = self.active_split() {
            let find = split.save.as_ref().map(|save| {
                Message::FindSave(
                    Path::new(save)
                        .file_name()
                        .map_or_else(|| save.clone(), |name| name.to_string_lossy().into_owned()),
                )
            });
            view = view.push(
                row![
                    text_input("Linked backup filename", &self.save_name)
                        .on_input(Message::SaveName),
                    button("Save link").on_press(Message::Apply(Action::LinkSave {
                        split: split.id,
                        name: self.save_name.clone(),
                    })),
                    button("Find backup").on_press_maybe(find),
                ]
                .spacing(8),
            );
        }
        view.into()
    }
}
