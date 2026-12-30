//! The rows that bring over what other organizers have: one click when they
//! say everything, and the one thing that's missing in the row when not.
use super::view::counted;
use super::*;
use crate::import::Found;
use gpui::component::menu::DropdownMenu as _;
use std::collections::BTreeSet;
use veyveytool_saves::{games::KNOWN, import::Space};
use widgets::card_title;

/// Other organizers' saves, and which of them need no more attention.
#[derive(Default)]
pub(in crate::app) struct Sources {
    found: Vec<Source>,
    is_searched: bool,
    /// The ids of what was imported or dismissed, also in earlier sessions.
    pub(in crate::app) handled: BTreeSet<String>,
}

impl Sources {
    pub(super) fn set(&mut self, found: Vec<Source>) {
        self.found = found;
        self.is_searched = true;
    }

    pub(super) fn all(&self) -> &[Source] {
        &self.found
    }

    /// What to offer without being asked.
    fn offered(&self) -> impl Iterator<Item = &Source> {
        (self.found.iter()).filter(|source| !self.handled.contains(&source.id))
    }

    fn get_mut(&mut self, id: &str) -> Option<&mut Source> {
        self.found.iter_mut().find(|source| source.id == id)
    }
}

/// Whether the saves have to be found before anything else.
fn is_missing(source: &Source) -> bool {
    source.problem.is_some() && source.profiles.is_empty()
}

/// What tells a save file from the others of the same game.
fn account(file: &std::path::Path) -> String {
    (file.parent().and_then(std::path::Path::file_name))
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

fn ids(sources: &[&Source]) -> Rc<[String]> {
    sources.iter().map(|source| source.id.clone()).collect()
}

impl super::Saves {
    /// What can be imported without asking anything, and whether it's new.
    /// `None` until the search is over.
    pub(in crate::app) fn ready_sources(&self) -> Option<Vec<(Found, bool)>> {
        let ready = self.sources.found.iter().filter(|source| source.is_ready());
        let ready = ready.map(|source| {
            let is_new = !self.sources.handled.contains(&source.id);
            (Found::Saves(Box::new(source.clone())), is_new)
        });
        self.sources.is_searched.then(|| ready.collect())
    }

    /// Makes sources that were found elsewhere known here.
    pub(in crate::app) fn add_sources(&mut self, sources: impl Iterator<Item = Source>) {
        for source in sources {
            match self.sources.get_mut(&source.id) {
                Some(known) => *known = source,
                None => self.sources.found.push(source),
            }
        }
    }

    /// How many saves are imported, and of how many, while an import runs.
    pub(in crate::app) fn progress(&self) -> Option<(usize, usize)> {
        self.progress
    }
}

impl Desktop {
    pub(in crate::app) fn import_action(&mut self, action: ImportAction, cx: &mut Context<Self>) {
        let sources = &mut self.saves.sources;
        match action {
            ImportAction::Start(ids) => {
                let chosen: Vec<_> = (sources.found.iter())
                    .filter(|source| ids.contains(&source.id))
                    .cloned()
                    .map(|mut source| {
                        // Trying again may work now.
                        if !is_missing(&source) {
                            source.problem = None;
                        }
                        source
                    })
                    .collect();
                self.saves
                    .send(veyveytool_saves::Request::ImportSources(chosen));
            }
            ImportAction::Game(id, game) => {
                if let Some(source) = sources.get_mut(&id) {
                    source.set_game(&game);
                    self.import_action(ImportAction::Start([id].into()), cx);
                }
            }
            ImportAction::Account(id, file) => {
                if let Some(source) = sources.get_mut(&id) {
                    source.save_file = Some(file);
                }
            }
            ImportAction::Relocate(id) => {
                self.choose_path(PathFor::Relocate(id), cx);
            }
            ImportAction::Folder => {
                self.choose_path(PathFor::ImportFolder, cx);
            }
            ImportAction::Dismiss(ids) => {
                sources.handled.extend(ids.iter().cloned());
                self.save_now(saver::SaveTarget::Session, cx);
            }
            ImportAction::Stop => {
                if let Some(worker) = &self.saves.worker {
                    worker.stop_import();
                }
            }
        }
    }

    pub(super) fn imported(
        &mut self,
        done: Vec<String>,
        waiting: Vec<Source>,
        cx: &mut Context<Self>,
    ) {
        let sources = &mut self.saves.sources;
        for source in waiting {
            sources.handled.remove(&source.id);
            match sources.get_mut(&source.id) {
                Some(known) => *known = source,
                None => sources.found.push(source),
            }
        }
        if !done.is_empty() {
            sources.handled.extend(done);
            self.save_now(saver::SaveTarget::Session, cx);
        }
    }

    /// Whether importing what's found brings the game along.
    pub(super) fn offers_game(&self, known: &veyveytool_saves::games::Known) -> bool {
        self.saves.sources.offered().any(|source| {
            source.is_ready()
                && veyveytool_saves::games::identify(&source.game, None)
                    .is_some_and(|game| game.name == known.name)
        })
    }

    pub(super) fn has_offers(&self) -> bool {
        self.saves.sources.offered().next().is_some()
    }

    /// A row for each source, before there's a library.
    pub(super) fn offers(&self, cx: &Context<Self>) -> AnyElement {
        let offered: Vec<_> = self.saves.sources.offered().collect();
        let ready: Vec<_> = (offered.iter().copied())
            .filter(|source| source.is_ready())
            .collect();
        let rows = (offered.iter().enumerate())
            .map(|(index, source)| self.offer(index, source, ready.len() > 1, false, cx));
        column()
            .child(
                row()
                    .pb_1()
                    .min_h(dp(36.))
                    .child(card_title("Other organizers").flex_1())
                    .when(ready.len() > 1, |line| {
                        line.child(self.import_all(&ready, cx))
                    }),
            )
            .children(rows)
            .into_any_element()
    }

    /// What isn't in the library yet, above it.
    pub(super) fn offers_bar(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let offered: Vec<_> = self.saves.sources.offered().collect();
        let (ready, others): (Vec<_>, Vec<_>) =
            (offered.iter().copied()).partition(|source| source.is_ready());
        if offered.is_empty() {
            return None;
        }
        let mut bar = column().px_4().border_b_1().border_color(DIVIDER.rgb());
        if let [first, _, ..] = ready[..] {
            let same = ready
                .iter()
                .all(|source| source.organizer == first.organizer);
            let saves = ready.iter().map(|source| source.saves()).sum();
            let space = ready.iter().filter_map(|source| source.space);
            let games = ready.iter().map(|source| source.game.as_str());
            bar = bar.child(offer_row(
                "saves-offer-all",
                if same {
                    first.organizer.clone()
                } else {
                    "Other organizers".into()
                },
                label(format!(
                    "{} · {} · {}",
                    counted(saves, "save", "saves"),
                    games.collect::<Vec<_>>().join(", "),
                    space.sum::<Space>()
                ))
                .text_color(MUTED.rgb()),
                row()
                    .gap_2()
                    .child(self.import_all(&ready, cx))
                    .child(self.dismiss("saves-offer-all-dismiss", ids(&ready), cx)),
            ));
        } else {
            bar = bar.children(
                (ready.iter().enumerate())
                    .map(|(index, source)| self.offer(index, source, false, true, cx)),
            );
        }
        let rows = (others.iter().enumerate())
            .map(|(index, source)| self.offer(ready.len() + index, source, false, true, cx));
        Some(bar.children(rows).into_any_element())
    }

    /// Everything other organizers have, also what was imported already.
    pub(in crate::app) fn source_settings(
        &self,
        cx: &Context<Self>,
    ) -> Option<widgets::SettingsSection> {
        let known = &self.saves.sources;
        // One that was found elsewhere since then is done.
        let sources: Vec<_> = (known.all().iter())
            .filter(|source| !(is_missing(source) && known.handled.contains(&source.id)))
            .collect();
        if sources.is_empty() {
            return None;
        }
        let section = widgets::SettingsSection::new("Other organizers");
        let rows = sources.iter().enumerate();
        Some(rows.fold(section, |section, (index, source)| {
            section.child(self.offer(index, source, true, false, cx))
        }))
    }

    fn import_all(&self, ready: &[&Source], cx: &Context<Self>) -> Button {
        self.button(
            "saves-offer-import-all",
            "Import all",
            Action::Saves(SavesAction::Import(ImportAction::Start(ids(ready)))),
            self.saves.progress.is_none(),
            cx,
        )
        .primary()
        .tooltip("Copies the saves. The other organizer's files stay as they are.")
    }

    fn dismiss(
        &self,
        id: impl Into<SharedString>,
        ids: Rc<[String]>,
        cx: &Context<Self>,
    ) -> Button {
        self.icon_button(
            id,
            "close",
            "Hide · Still under More",
            Action::Saves(SavesAction::Import(ImportAction::Dismiss(ids))),
            true,
            cx,
        )
    }

    fn offer(
        &self,
        index: usize,
        source: &Source,
        several: bool,
        dismissable: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let import = |action| Action::Saves(SavesAction::Import(action));
        let idle = self.saves.progress.is_none();
        let id = source.id.clone();
        let detail = match &source.problem {
            Some(problem) if is_missing(source) => label(format!(
                "{problem} · {}",
                veyveytool_saves::paths::short(&source.folder)
            ))
            .text_color(Theme::global(cx).danger),
            Some(problem) => label(problem.clone()).text_color(Theme::global(cx).danger),
            None => label(format!(
                "{} · {} in {}{}",
                source.organizer,
                counted(source.saves(), "save", "saves"),
                counted(source.profiles.len(), "profile", "profiles"),
                (source.space).map_or_else(String::new, |space| format!(" · {space}"))
            ))
            .text_color(MUTED.rgb()),
        };
        let mut controls = row().gap_2();
        if is_missing(source) {
            controls = controls.child(
                self.button(
                    format!("saves-offer-folder-{index}"),
                    "Choose folder",
                    import(ImportAction::Relocate(id.clone())),
                    idle,
                    cx,
                )
                .small()
                .tooltip("Where the saves are now. They're imported from there."),
            );
        } else if source.game.is_empty() {
            controls = controls.child(self.offer_game(index, source, idle, cx));
        } else {
            if !source.accounts.is_empty() {
                controls = controls.child(self.offer_account(index, source, cx));
            }
            let button = self
                .button(
                    format!("saves-offer-import-{index}"),
                    if source.problem.is_some() {
                        "Try again"
                    } else {
                        "Import"
                    },
                    import(ImportAction::Start([id.clone()].into())),
                    idle,
                    cx,
                )
                .small();
            controls = controls.child(if several { button } else { button.primary() });
        }
        if dismissable {
            controls = controls.child(self.dismiss(
                format!("saves-offer-dismiss-{index}"),
                [id].into(),
                cx,
            ));
        }
        let title = if source.game.is_empty() {
            source.organizer.clone()
        } else {
            source.game.clone()
        };
        offer_row(format!("saves-offer-{index}"), title, detail, controls).into_any_element()
    }

    /// Which game a folder's saves are from, if nothing says.
    fn offer_game(
        &self,
        index: usize,
        source: &Source,
        enabled: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let desktop = cx.entity();
        let mut names: Vec<String> = Vec::new();
        if source.fits.is_empty() {
            names.extend(self.saves.view.games.iter().map(|game| game.name.clone()));
        }
        for known in KNOWN {
            let there = |name: &String| {
                veyveytool_saves::games::identify(name, None)
                    .is_some_and(|other| other.name == known.name)
            };
            if (source.fits.is_empty() || source.fits.contains(&known.name))
                && !names.iter().any(there)
            {
                names.push(known.name.to_owned());
            }
        }
        let id = source.id.clone();
        Button::new(SharedString::from(format!("saves-offer-game-{index}")))
            .small()
            .label("Choose game")
            .primary()
            .disabled(!enabled)
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                for name in &names {
                    let action = ImportAction::Game(id.clone(), name.clone());
                    menu = menu.item(Self::menu_action(
                        &desktop,
                        name.clone(),
                        Action::Saves(SavesAction::Import(action)),
                    ));
                }
                menu
            })
    }

    /// Which of several Steam accounts' saves is the one in use.
    fn offer_account(
        &self,
        index: usize,
        source: &Source,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let desktop = cx.entity();
        let chosen = source.save_file.clone().unwrap_or_default();
        let (id, accounts) = (source.id.clone(), source.accounts.clone());
        Button::new(SharedString::from(format!("saves-offer-account-{index}")))
            .small()
            .ghost()
            .label(account(&chosen))
            .accessibility_label(format!("Steam account: {}", account(&chosen)))
            .tooltip(format!("Saves are loaded to {}", chosen.display()))
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                for file in &accounts {
                    let action = ImportAction::Account(id.clone(), file.clone());
                    menu = menu.item(
                        Self::menu_action(
                            &desktop,
                            account(file),
                            Action::Saves(SavesAction::Import(action)),
                        )
                        .checked(*file == chosen),
                    );
                }
                menu
            })
    }
}

pub(super) fn offer_row(
    id: impl Into<SharedString>,
    title: impl Into<SharedString>,
    detail: Div,
    controls: impl IntoElement,
) -> Stateful<Div> {
    row()
        .id(id.into())
        .min_h(dp(ROW_HEIGHT))
        .gap_3()
        .child(
            column()
                .flex_1()
                .min_w_0()
                .py_2()
                .child(label(title.into()).truncate())
                .child(detail.text_size(dp(12.)).truncate()),
        )
        .child(controls)
}
