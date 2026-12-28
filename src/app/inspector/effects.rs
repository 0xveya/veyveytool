//! Lists of the player that say what the special effects of a game are.
use super::*;
use crate::app::widgets::SettingsSection;
use std::path::PathBuf;
use veyveytool_labels::effects;

/// The games whose special effects can be named.
const GAMES: [Title; 4] = [
    Title::DarkSoulsRemastered,
    Title::DarkSouls2Scholar,
    Title::DarkSouls3,
    Title::EldenRing,
];

fn dir() -> anyhow::Result<PathBuf> {
    Ok(config::dir()?.join("effect-names"))
}

/// The lists kept from before.
pub(super) fn load() -> anyhow::Result<(effects::Lists, Option<anyhow::Error>)> {
    Ok(effects::Lists::load(&dir()?, &GAMES.map(Title::short)))
}

pub(super) fn import(title: Title) -> Action {
    Action::Inspector(InspectorAction::Label(labels::Edit::ImportList(title)))
}

impl Desktop {
    /// Lets the player pick a list for the special effects of `title`.
    pub(super) fn import_effects(&mut self, title: Title, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import".into()),
        });
        cx.spawn(async move |this, cx| {
            let file = match picker.await {
                Ok(Ok(Some(files))) => files.into_iter().next(),
                Ok(Ok(None)) => None,
                Ok(Err(_)) | Err(_) => {
                    let _ = this.update(cx, |this, cx| {
                        this.set_status("File picker unavailable".into(), true);
                        cx.notify();
                    });
                    None
                }
            };
            let Some(file) = file else { return };
            let _ = this.update(cx, |this, cx| this.read_effects(title, file, cx));
        })
        .detach();
    }

    /// Reads the list in `file`, which takes the place of the one there was.
    pub(super) fn read_effects(&mut self, title: Title, file: PathBuf, cx: &mut Context<Self>) {
        let read = move || {
            let text = std::fs::read(&file)?;
            let list = effects::read(&String::from_utf8_lossy(&text))?;
            effects::save(&dir()?, title.short(), Some(&list))?;
            anyhow::Ok(Some(list))
        };
        self.change_effects(title, "Import", read, cx);
    }

    pub(super) fn remove_effects(&mut self, title: Title, cx: &mut Context<Self>) {
        let remove = move || {
            effects::save(&dir()?, title.short(), None)?;
            Ok(None)
        };
        self.change_effects(title, "Remove", remove, cx);
    }

    fn change_effects(
        &mut self,
        title: Title,
        what: &'static str,
        change: impl FnOnce() -> anyhow::Result<Option<effects::List>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let changed = cx.background_executor().spawn(async move { change() });
        cx.spawn(async move |this, cx| {
            let result = changed.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(list) => {
                        let game = title.label();
                        let status = match &list {
                            Some(list) => format!("{} special effects of {game} named", list.len()),
                            None => format!("Removed the special effect names of {game}"),
                        };
                        let book = &mut this.inspector.labels.book;
                        Arc::make_mut(&mut book.effects).put(title.short(), list);
                        this.labels_changed();
                        this.set_status(status, false);
                    }
                    Err(error) => {
                        this.set_status(format!("{what} special effect names: {error:#}"), true);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The lists there are, and a way to bring one in.
    pub(in crate::app) fn effect_settings(
        &self,
        section: SettingsSection,
        cx: &Context<Self>,
    ) -> SettingsSection {
        let desktop = cx.entity();
        let games = Button::new("effect-names")
            .small()
            .label("Import")
            .accessibility_label("Import special effect names")
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                GAMES.into_iter().fold(menu, |menu, title| {
                    menu.item(Self::menu_action(&desktop, title.label(), import(title)))
                })
            });
        let section = section.setting("Special effect names", games);
        GAMES.into_iter().fold(section, |section, title| {
            let Some(list) = self.inspector.labels.book.effects.get(title.short()) else {
                return section;
            };
            let remove = Action::Inspector(InspectorAction::Label(labels::Edit::RemoveList(title)));
            let id = format!("effect-names-{}", title.short());
            let shown = row()
                .gap_2()
                .child(muted(format!("{} names", list.len())))
                .child(self.icon_button(id, "delete", "Remove", remove, true, cx));
            section.child(
                row()
                    .gap_4()
                    .pl_4()
                    .child(label(title.label()).flex_1().truncate())
                    .child(shown),
            )
        })
    }
}
