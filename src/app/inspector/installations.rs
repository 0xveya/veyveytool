//! Installation discovery, validation and persistence stay on background workers.
use super::*;
use gpui::component::menu::DropdownMenu as _;
use veyveytool_inspector::{Discovery, Installation, InstallationConfig, InstallationSource};

const FILE: &str = crate::settings::INSTALLATIONS.file;

pub(super) struct State {
    started: bool,
    pub ready: bool,
    pub config: InstallationConfig,
    pub found: Discovery,
    pub edition: Title,
    pub error: Option<String>,
    writable: bool,
    busy: bool,
    saving: bool,
    save_again: bool,
    path: Option<Entity<InputState>>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            started: false,
            ready: false,
            config: Default::default(),
            found: Default::default(),
            edition: Title::DarkSoulsRemastered,
            error: None,
            writable: true,
            busy: false,
            saving: false,
            save_again: false,
            path: None,
        }
    }
}

#[derive(Clone, Debug)]
pub(in crate::app) enum FolderAction {
    Add,
    EnterPath,
    Validate,
    Edition(Title),
    Remove(String),
    Use(String),
    Save,
}

impl Desktop {
    #[cfg(all(feature = "unpacker", not(feature = "launch")))]
    pub(in crate::app) fn unpack_installs(&self) -> Option<Vec<(String, String)>> {
        if !self.inspector.installations.ready {
            return None;
        }
        Some(
            self.inspector
                .installations
                .found
                .installations
                .iter()
                .filter(|install| install.edition != Title::DarkSoulsRemastered)
                .map(|install| {
                    (
                        format!("{} · {}", install.edition.label(), install.source.label()),
                        install.root.display().to_string(),
                    )
                })
                .collect(),
        )
    }

    #[cfg(all(feature = "unpacker", not(feature = "launch")))]
    pub(in crate::app) fn attached_install(&self) -> Option<String> {
        let title = title_of(self.snapshot.game?)?;
        if title == Title::DarkSoulsRemastered || !self.plays(title) {
            return None;
        }
        Some(self.chosen_installation(title)?.root.display().to_string())
    }

    pub(in crate::app) fn ensure_installations(&mut self, cx: &mut Context<Self>) {
        if self.inspector.installations.started {
            return;
        }
        self.inspector.installations.started = true;
        cx.spawn(async move |this, cx| {
            let (config, mut found) = cx
                .background_executor()
                .spawn(async {
                    (
                        config::load::<InstallationConfig>(FILE).and_then(|config| {
                            anyhow::ensure!(
                                config.version == 1,
                                "Unsupported installations.toml version {}",
                                config.version
                            );
                            Ok(config)
                        }),
                        veyveytool_inspector::discover(),
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let state = &mut this.inspector.installations;
                match config {
                    Ok(config) => {
                        config.merge(&mut found);
                        state.config = config;
                    }
                    Err(error) => {
                        state.error = Some(format!("{error:#}"));
                        state.writable = false;
                    }
                }
                state.found = found;
                state.ready = true;
                cx.notify();
            });
        })
        .detach();
    }

    /// Takes over folders that are in another layer than `before`.
    #[cfg(feature = "lua")]
    pub(in crate::app) fn read_installations_again(
        &mut self,
        before: &config::Layer,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        if !self.inspector.installations.ready {
            return Ok(());
        }
        let now = &self.inspector.installations.config;
        let config: InstallationConfig = config::load_again(FILE, now, before)?;
        let edition = self.inspector.installations.edition;
        self.inspector.installations = State {
            edition,
            ..State::default()
        };
        for title in config.selected.keys().chain(config.active.values()) {
            self.invalidate_installation(*title, cx);
        }
        self.ensure_installations(cx);
        Ok(())
    }

    pub(super) fn chosen_installation(&self, title: Title) -> Option<Installation> {
        let state = &self.inspector.installations;
        state.config.choose(&state.found, title).ok().cloned()
    }

    fn save_installations(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.inspector.installations;
        if !state.writable {
            return;
        }
        if state.saving {
            state.save_again = true;
            return;
        }
        state.saving = true;
        let config = state.config.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { config::save(FILE, &config) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let state = &mut this.inspector.installations;
                state.saving = false;
                if let Err(error) = result {
                    state.error = Some(format!("Save game folders: {error:#}"));
                }
                if std::mem::take(&mut state.save_again) {
                    this.save_installations(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn invalidate_installation(&mut self, title: Title, cx: &mut Context<Self>) {
        self.inspector.generation += 1;
        self.inspector.enemies.catalogs.clear();
        self.inspector.enemies.data.clear();
        self.inspector.enemies.forms.clear();
        self.inspector.enemies.selected.clear();
        self.inspector.clear_encounter(title);
        self.inspector.lua.clear();
        #[cfg(feature = "viewer3d")]
        {
            self.inspector.view3d.invalidate();
            self.inspector.view3d = View3d::default();
            self.maps.map3d.forget_scenes();
        }
        self.ensure_catalog(title, cx);
    }

    fn validate_folder(&mut self, root: std::path::PathBuf, cx: &mut Context<Self>) {
        let state = &mut self.inspector.installations;
        if state.busy || !state.writable {
            return;
        }
        state.busy = true;
        state.error = None;
        let edition = state.edition;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { Installation::manual(edition, &root) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let state = &mut this.inspector.installations;
                state.busy = false;
                match result {
                    Ok(install) => {
                        if !state.config.manual.iter().any(|item| item.id == install.id) {
                            state.config.manual.push(install.clone());
                            state.found.installations.push(install.clone());
                        }
                        state
                            .config
                            .active
                            .insert(edition_group(edition).into(), edition);
                        state.config.selected.insert(edition, install.id);
                        state.path = None;
                        this.save_installations(cx);
                        this.invalidate_installation(edition, cx);
                    }
                    Err(error) => state.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::app) fn folder_action(
        &mut self,
        action: FolderAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            FolderAction::Edition(edition) => self.inspector.installations.edition = edition,
            FolderAction::Save => self.save_installations(cx),
            FolderAction::EnterPath => {
                self.inspector.installations.path =
                    Some(cx.new(|cx| InputState::new(window, cx).placeholder("Game folder path")));
            }
            FolderAction::Validate => {
                if let Some(state) = &self.inspector.installations.path {
                    let root = std::path::PathBuf::from(state.read(cx).value().trim());
                    self.validate_folder(root, cx);
                }
            }
            FolderAction::Add => {
                let picker = cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some("Add game folder".into()),
                });
                cx.spawn(async move |this, cx| {
                    let result = picker.await;
                    let _ = this.update(cx, |this, cx| {
                        match result {
                            Ok(Ok(Some(paths))) => {
                                if let Some(root) = paths.into_iter().next() {
                                    this.validate_folder(root, cx);
                                }
                            }
                            Ok(Ok(None)) => {}
                            error => {
                                this.inspector.installations.error = Some(format!(
                                    "Folder picker unavailable: {error:?}. Use Enter path"
                                ));
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            FolderAction::Use(id) => {
                if let Some(install) = self
                    .inspector
                    .installations
                    .found
                    .installations
                    .iter()
                    .find(|install| install.id == id)
                {
                    let title = install.edition;
                    self.inspector
                        .installations
                        .config
                        .active
                        .insert(edition_group(title).into(), title);
                    self.inspector
                        .installations
                        .config
                        .selected
                        .insert(title, id);
                    self.save_installations(cx);
                    self.invalidate_installation(title, cx);
                }
            }
            FolderAction::Remove(id) => {
                let state = &mut self.inspector.installations;
                if let Some(install) = state
                    .found
                    .installations
                    .iter()
                    .find(|install| install.id == id)
                {
                    let title = install.edition;
                    if install.source == InstallationSource::Steam {
                        state.config.hidden.push(id.clone());
                    }
                    state.config.manual.retain(|install| install.id != id);
                    state.found.installations.retain(|install| install.id != id);
                    state.config.selected.retain(|_, selected| *selected != id);
                    self.save_installations(cx);
                    self.invalidate_installation(title, cx);
                }
            }
        }
        cx.notify();
    }

    pub(in crate::app) fn game_folders_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> widgets::SettingsSection {
        self.ensure_installations(cx);
        let desktop = cx.entity();
        let edition = self.inspector.installations.edition;
        let chosen = edition;
        let layer = config::layer();
        let can_add = layer.place("installations.manual").is_none();
        let mut view = widgets::SettingsSection::new("Game folders")
            .action(
                Button::new("folder-edition")
                    .small()
                    .ghost()
                    .label(edition.label())
                    .tooltip("The game that added folders are for")
                    .dropdown_caret(true)
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                        for edition in Title::ALL {
                            let action = Action::GameFolder(FolderAction::Edition(edition));
                            menu = menu.item(
                                Desktop::menu_action(&desktop, edition.label(), action)
                                    .checked(edition == chosen),
                            );
                        }
                        menu
                    }),
            )
            .action(
                self.button(
                    "folder-path",
                    "Enter path",
                    Action::GameFolder(FolderAction::EnterPath),
                    can_add && self.inspector.installations.writable,
                    cx,
                )
                .small()
                .ghost(),
            )
            .action(
                self.button(
                    "folder-add",
                    "Add folder",
                    Action::GameFolder(FolderAction::Add),
                    can_add
                        && self.inspector.installations.ready
                        && !self.inspector.installations.busy
                        && self.inspector.installations.writable,
                    cx,
                )
                .small(),
            );
        let state = &self.inspector.installations;
        if !state.ready {
            view = view.child(muted("Finding game folders…"));
        } else if state.found.installations.is_empty() {
            view = view.child(muted("No game folders added"));
        }
        for (index, install) in state.found.installations.iter().enumerate() {
            let selected = self
                .chosen_installation(install.edition)
                .is_some_and(|chosen| chosen.id == install.id);
            view = view.found_by(
                install.label.clone(),
                column()
                    .gap_1()
                    .child(
                        row()
                            .gap_2()
                            .child(
                                label(format!("{} · {}", install.label, install.source.label()))
                                    .flex_1(),
                            )
                            .child(
                                self.button(
                                    format!("folder-use-{index}"),
                                    if selected { "Selected" } else { "Use" },
                                    Action::GameFolder(FolderAction::Use(install.id.clone())),
                                    !selected && state.writable,
                                    cx,
                                )
                                .small(),
                            )
                            .child(
                                self.button(
                                    format!("folder-remove-{index}"),
                                    "Remove",
                                    Action::GameFolder(FolderAction::Remove(install.id.clone())),
                                    state.writable,
                                    cx,
                                )
                                .small()
                                .ghost(),
                            ),
                    )
                    .child(
                        muted(veyveytool_saves::paths::short(&install.root))
                            .text_size(dp(11.))
                            .truncate(),
                    ),
            );
            for path in ["manual", "hidden", "selected"] {
                view = view.kept(&format!("installations.{path}"));
            }
        }
        for error in &state.found.diagnostics {
            view = view.child(
                label(error.clone())
                    .text_color(Theme::global(cx).danger)
                    .text_size(dp(12.)),
            );
        }
        if let Some(error) = &state.error {
            view = view.child(
                label(error.clone())
                    .text_color(Theme::global(cx).danger)
                    .text_size(dp(12.)),
            );
        }
        if state.busy {
            view = view.child(muted("Validating folder…"));
        }
        if let Some(input) = &state.path {
            view = view.child(
                row()
                    .gap_2()
                    .child(Input::new(input).small().flex_1())
                    .child(
                        self.button(
                            "folder-validate",
                            "Add",
                            Action::GameFolder(FolderAction::Validate),
                            !state.busy && state.writable,
                            cx,
                        )
                        .small(),
                    ),
            );
        }
        if state
            .error
            .as_ref()
            .is_some_and(|error| error.starts_with("Save game folders:"))
        {
            view = view.child(
                self.button(
                    "folder-save",
                    "Retry save",
                    Action::GameFolder(FolderAction::Save),
                    state.writable,
                    cx,
                )
                .small(),
            );
        }
        view
    }

    pub(super) fn installation_selector(&self, title: Title, cx: &Context<Self>) -> AnyElement {
        let installs: Vec<_> = self
            .inspector
            .installations
            .found
            .installations
            .iter()
            .filter(|install| edition_group(install.edition) == edition_group(title))
            .cloned()
            .collect();
        let label = self
            .chosen_installation(title)
            .map(|install| place(&install))
            .unwrap_or_else(|| "Choose game folder".into());
        let mut choices: Vec<_> = (installs.into_iter())
            .map(|install| {
                let text = place(&install);
                Choice::new(text, Action::GameFolder(FolderAction::Use(install.id)))
            })
            .collect();
        choices.push(Choice::Line);
        let settings = Action::Go(Destination::Settings("Game folders"));
        choices.push(Choice::new("Game folders", settings));
        let button = Button::new("inspector-installation")
            .xsmall()
            .ghost()
            .label(label);
        Self::choose_with(button, Anchor::TopLeft, choices, cx)
    }
}

fn edition_group(title: Title) -> &'static str {
    if title == Title::DarkSoulsPtde {
        "dsr"
    } else {
        title.short()
    }
}

fn place(install: &Installation) -> String {
    let root = veyveytool_saves::paths::short(&install.root);
    format!("{} · {root}", install.source.label())
}
