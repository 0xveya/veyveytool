use anyhow::{Context, Result, ensure};
use bawa::app::App;
use iced::{
    Element, Fill, Task,
    widget::{Space, button, column, pick_list, row, rule, text, text_input},
};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Debug, Clone)]
pub enum Message {
    Refresh,
    GameName(String),
    LivePath(String),
    ProfileName(String),
    BackupName(String),
    Filter(String),
    SelectSave(String),
    CancelRestore,
    Apply(Action),
    Finished(Result<Snapshot, String>),
}

#[derive(Debug, Clone)]
pub enum Action {
    Read,
    SelectGame(String),
    SelectProfile(String),
    AddGame(String, String),
    AddProfile { game: String, name: String },
    Backup { selection: Selection, name: String },
    Restore { selection: Selection, save: String },
}

#[derive(Debug, Clone)]
pub struct Selection {
    game: String,
    profile: String,
    live: PathBuf,
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    games: Vec<String>,
    game: Option<String>,
    profiles: Vec<String>,
    profile: Option<String>,
    live: Option<PathBuf>,
    saves: Vec<String>,
    active: Option<String>,
}

#[derive(Default)]
pub struct Saves {
    state: Snapshot,
    game_name: String,
    live_path: String,
    profile_name: String,
    backup_name: String,
    filter: String,
    restore: Option<String>,
    busy: bool,
    status: String,
}

impl Saves {
    pub fn find_backup(&mut self, name: String) {
        self.filter = name;
    }

    pub fn refresh(&mut self) -> Task<Message> {
        self.update(Message::Refresh)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::GameName(name) => self.game_name = name,
            Message::LivePath(path) => self.live_path = path,
            Message::ProfileName(name) => self.profile_name = name,
            Message::BackupName(name) => self.backup_name = name,
            Message::Filter(filter) => self.filter = filter,
            Message::SelectSave(save) => self.restore = Some(save),
            Message::CancelRestore => self.restore = None,
            Message::Refresh => return self.apply(Action::Read),
            Message::Apply(action) => return self.apply(action),
            Message::Finished(result) => {
                self.busy = false;
                match result {
                    Ok(state) => {
                        self.state = state;
                        self.status.clear();
                    }
                    Err(error) => self.status = error,
                }
            }
        }
        Task::none()
    }

    fn apply(&mut self, action: Action) -> Task<Message> {
        if self.busy {
            return Task::none();
        }
        self.restore = None;
        self.busy = true;
        self.status.clear();
        Task::perform(
            async move { apply(action).map_err(|error| format!("{error:#}")) },
            Message::Finished,
        )
    }

    pub fn view(&self) -> Element<'_, Message> {
        let games = pick_list(
            self.state.games.as_slice(),
            self.state.game.as_ref(),
            |game| Message::Apply(Action::SelectGame(game)),
        )
        .placeholder("Choose game");
        let profiles = pick_list(
            self.state.profiles.as_slice(),
            self.state.profile.as_ref(),
            |profile| Message::Apply(Action::SelectProfile(profile)),
        )
        .placeholder("Choose profile");
        let mut view = column![
            row![
                games,
                profiles,
                Space::new().width(Fill),
                button("Refresh").on_press_maybe((!self.busy).then_some(Message::Refresh)),
            ]
            .spacing(10),
            row![
                text_input("Game name", &self.game_name)
                    .on_input(Message::GameName)
                    .width(145),
                text_input("Absolute path to live save", &self.live_path)
                    .on_input(Message::LivePath),
                button("Add game").on_press_maybe(
                    (!self.busy
                        && !self.game_name.trim().is_empty()
                        && !self.live_path.trim().is_empty())
                    .then(|| {
                        Message::Apply(Action::AddGame(
                            self.game_name.clone(),
                            self.live_path.clone(),
                        ))
                    })
                ),
            ]
            .spacing(8),
        ]
        .spacing(14);
        if let Some(game) = &self.state.game {
            view = view.push(
                row![
                    text_input("Profile name", &self.profile_name)
                        .on_input(Message::ProfileName)
                        .width(190),
                    button("Add profile").on_press_maybe(
                        (!self.busy && !self.profile_name.trim().is_empty()).then(|| {
                            Message::Apply(Action::AddProfile {
                                game: game.clone(),
                                name: self.profile_name.clone(),
                            })
                        })
                    ),
                ]
                .spacing(8),
            );
        }
        if let Some(live) = &self.state.live {
            view = view.push(text(format!("Live save · {}", live.display())).size(14));
        }
        if let (Some(game), Some(profile), Some(live)) =
            (&self.state.game, &self.state.profile, &self.state.live)
        {
            let selection = Selection {
                game: game.clone(),
                profile: profile.clone(),
                live: live.clone(),
            };
            view = view.push(rule::horizontal(1)).push(
                row![
                    text_input("Backup filename", &self.backup_name)
                        .on_input(Message::BackupName)
                        .width(190),
                    button("Back up").on_press_maybe(
                        (!self.busy && !self.backup_name.trim().is_empty()).then(|| {
                            Message::Apply(Action::Backup {
                                selection: selection.clone(),
                                name: self.backup_name.clone(),
                            })
                        })
                    ),
                ]
                .spacing(8),
            );
            view = view.push(text_input("Filter backups", &self.filter).on_input(Message::Filter));
            let query = self.filter.to_lowercase();
            for save in self
                .state
                .saves
                .iter()
                .filter(|name| name.to_lowercase().contains(&query))
            {
                let label = if self.state.active.as_ref() == Some(save) {
                    format!("{save} · last restored")
                } else {
                    save.clone()
                };
                view = view.push(
                    row![
                        text(label).size(14).width(Fill),
                        button("Restore…").on_press_maybe(
                            (!self.busy).then(|| Message::SelectSave(save.clone()))
                        ),
                    ]
                    .spacing(8)
                    .align_y(iced::Center),
                );
                if self.restore.as_ref() == Some(save) {
                    view = view.push(
                        column![
                            text(format!(
                                "Close the game before replacing {}.",
                                live.display()
                            ))
                            .size(14),
                            row![
                                button("Replace live save").on_press(Message::Apply(
                                    Action::Restore {
                                        selection: selection.clone(),
                                        save: save.clone(),
                                    }
                                )),
                                button("Cancel").on_press(Message::CancelRestore),
                            ]
                            .spacing(8)
                        ]
                        .spacing(8),
                    );
                }
            }
            if self.state.saves.is_empty() {
                view = view.push(text("No backups in this profile.").size(14));
            }
        }
        if self.busy {
            view = view.push(text("Working with Bawa’s library…").size(14));
        } else if !self.status.is_empty() {
            view = view.push(text(&self.status).size(14));
        }
        view.into()
    }
}

fn apply(action: Action) -> Result<Snapshot> {
    // Bawa's TUI configuration parses the process arguments on first access.
    bawa::config::SKIP_CONFIG.call_once(|| {});
    let mut bawa = App::new().context("Open Bawa’s library")?;
    match action {
        Action::Read => {}
        Action::SelectGame(name) => select_game(&mut bawa, &name)?,
        Action::SelectProfile(name) => select_profile(&mut bawa, &name)?,
        Action::AddGame(name, path) => {
            let name = filename(&name)?;
            let path = Path::new(path.trim());
            ensure!(
                path.is_absolute() && path.is_file(),
                "Choose an existing live save by absolute path"
            );
            ensure!(name != "active_game", "Choose another game name");
            bawa.games.create_game(name, path)?;
            bawa = App::new()?;
            select_game(&mut bawa, name)?;
        }
        Action::AddProfile { game, name } => {
            let name = filename(&name)?;
            let active_game = bawa.games.get_game_mut().context("Choose a game")?;
            ensure!(
                active_game.name() == game,
                "Bawa’s active game changed. Refresh and try again"
            );
            active_game.create_profile(name)?;
            bawa = App::new()?;
            select_profile(&mut bawa, name)?;
        }
        Action::Backup { selection, name } => {
            let name = filename(&name)?;
            validate_selection(&bawa, &selection)?;
            let profile = bawa.games.get_profile().context("Choose a profile")?;
            copy_save(&selection.live, &profile.path.join(name), false)
                .context("Back up the live save")?;
            bawa = App::new()?;
        }
        Action::Restore { selection, save } => {
            validate_selection(&bawa, &selection)?;
            let active_game = bawa.games.get_game_mut().context("Choose a game")?;
            let library = active_game.path.canonicalize()?;
            let active_profile = active_game.get_profile_mut().context("Choose a profile")?;
            ensure!(
                active_profile.get_file_rel_paths(false).contains(&save),
                "The backup changed. Refresh and try again"
            );
            let live = &selection.live;
            let backup = active_profile.path.join(save);
            let source = backup.canonicalize()?;
            ensure!(
                source.starts_with(active_profile.path.canonicalize()?),
                "The backup points outside the profile"
            );
            let destination = match live.canonicalize() {
                Ok(path) => path,
                Err(error)
                    if error.kind() == std::io::ErrorKind::NotFound && !live.is_symlink() =>
                {
                    live.parent()
                        .context("Missing live-save directory")?
                        .canonicalize()?
                        .join(live.file_name().context("Missing live-save filename")?)
                }
                Err(error) => return Err(error.into()),
            };
            ensure!(
                source != destination && !destination.starts_with(library),
                "The live save points inside the backup library"
            );
            copy_save(&source, &destination, true).context("Restore the live save")?;
            active_profile
                .update_active_save_file(&backup)
                .context("Save restored, but Bawa could not mark the backup active")?;
        }
    }
    Ok(snapshot(&bawa))
}

fn filename(input: &str) -> Result<&str> {
    let name = input.trim();
    ensure!(
        matches!(
            Path::new(name).components().next(),
            Some(Component::Normal(_))
        ) && Path::new(name)
            .file_name()
            .is_some_and(|filename| filename == name)
            && name != ".state",
        "Enter a single name without path separators"
    );
    Ok(name)
}

fn validate_selection(bawa: &App, selection: &Selection) -> Result<()> {
    let game = bawa.games.get_game().context("Choose a game")?;
    ensure!(
        game.name() == selection.game && game.savefile_path.as_ref() == Some(&selection.live),
        "Bawa’s active game changed. Refresh and try again"
    );
    let profile = game.get_profile().context("Choose a profile")?;
    ensure!(
        profile.name() == selection.profile,
        "Bawa’s active profile changed. Refresh and try again"
    );
    Ok(())
}

fn copy_save(source: &Path, destination: &Path, replace: bool) -> Result<()> {
    ensure!(source.is_file(), "The source save is missing");
    let temporary = NamedTempFile::new_in(destination.parent().context("Missing save directory")?)?;
    fs::copy(source, temporary.path())?;
    if replace && destination.exists() {
        temporary
            .as_file()
            .set_permissions(destination.metadata()?.permissions())?;
    }
    temporary.as_file().sync_all()?;
    if replace {
        temporary.persist(destination)?;
    } else {
        temporary
            .persist_noclobber(destination)
            .context("Choose an unused backup filename")?;
    }
    Ok(())
}

fn select_game(bawa: &mut App, name: &str) -> Result<()> {
    let games = &mut bawa.games;
    let index = games
        .inner
        .items
        .iter()
        .position(|game| game.name() == name)
        .context("Game no longer exists")?;
    games.inner.state.select(Some(index));
    games.select_game()?;
    Ok(())
}

fn select_profile(bawa: &mut App, name: &str) -> Result<()> {
    let game = bawa.games.get_game_mut().context("Choose a game")?;
    let index = game
        .profiles
        .items
        .iter()
        .position(|profile| profile.name() == name)
        .context("Profile no longer exists")?;
    game.profiles.state.select(Some(index));
    game.select_profile()?;
    Ok(())
}

fn snapshot(bawa: &App) -> Snapshot {
    let games = &bawa.games;
    let mut state = Snapshot {
        games: games
            .inner
            .items
            .iter()
            .map(|game| game.name().into_owned())
            .collect(),
        ..Snapshot::default()
    };
    state.games.sort();
    if let Some(game) = games.get_game() {
        state.game = Some(game.name().into_owned());
        state.profiles = game
            .profiles
            .items
            .iter()
            .map(|profile| profile.name().into_owned())
            .collect();
        state.profiles.sort();
        state.live = game.savefile_path.clone();
        if let Some(profile) = game.get_profile() {
            state.profile = Some(profile.name().into_owned());
            state.saves = profile.get_file_rel_paths(false);
            state.saves.sort();
            state.active = profile.get_active_save_file().and_then(|path| {
                path.strip_prefix(&profile.path)
                    .ok()
                    .map(|name| name.to_string_lossy().into_owned())
            });
        }
    }
    state
}
