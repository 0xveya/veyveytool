//! Actions on custom workspaces, and on their icons and the app's.
use super::*;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Normalizes a user-entered image path (stripping whitespace/quotes and
/// expanding a leading `~/`). Returns `None` when the input is blank.
pub(in crate::app) fn expand_user_path(raw: &str, home: Option<&OsStr>) -> Option<PathBuf> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let expanded = match trimmed.strip_prefix("~/") {
        Some(rest) => home
            .map(|dir| Path::new(dir).join(rest))
            .unwrap_or_else(|| PathBuf::from(trimmed)),
        None => PathBuf::from(trimmed),
    };
    Some(expanded)
}

/// Moves the entry at `index` by `by` positions when the target stays in bounds.
fn move_entry_by<T>(entries: &mut Vec<T>, index: usize, by: isize) -> bool {
    let Some(target) = index.checked_add_signed(by) else {
        return false;
    };
    if index >= entries.len() || target >= entries.len() {
        return false;
    }
    let entry = entries.remove(index);
    entries.insert(target, entry);
    true
}

impl Desktop {
    pub(super) fn custom_workspace_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            Action::OpenCustom(id) => {
                // It can be one that another one stands in for.
                let id = self.workspaces.store.get(id).map_or(id, |shown| shown.id);
                self.ui.palette = None;
                self.workspaces.open = Some(id);
                self.workspaces.confirm_delete = None;
                self.workspaces.image_edit = None;
                self.used(veyveytool_core::home::Thing::Workspace(id), cx);
                if self.has_saves_pane(id) {
                    self.saves.has_keys = true;
                    window.focus(&self.ui.focus, cx);
                }
            }
            Action::RenameCustom(id) => {
                self.action(Action::OpenCustom(id), window, cx);
                self.focus_field(Field::WorkspaceName(id), window, cx);
            }
            Action::NewCustom => {
                let id = self.new_workspace(self.context().game);
                self.workspaces.open = Some(id);
                self.save_now(saver::SaveTarget::Workspaces, cx);
                self.focus_field(Field::WorkspaceName(id), window, cx);
            }
            Action::DeleteCustom(id) => self.delete_workspace(id, window, cx),
            Action::AddSlot(id, slot) => self.add_slot(id, slot, window, cx),
            Action::SendSlot(from, slot, to) => {
                let id = to.unwrap_or_else(|| {
                    let game = slot
                        .context()
                        .map_or(self.context().game, |(at, _)| at.game);
                    self.new_workspace(game)
                });
                if self.workspaces.store.add(id, slot)
                    && let Some(from) = from
                {
                    self.workspaces.store.remove_slot(from, slot);
                }
                self.workspaces.fresh.push((id, slot));
                self.save_now(saver::SaveTarget::Workspaces, cx);
                if to.is_none() {
                    self.action(Action::RenameCustom(id), window, cx);
                } else if let Some(workspace) = self.workspaces.store.get(id) {
                    let done = from.map_or("Added", |_| "Moved");
                    self.set_status(format!("{done} to {}", workspace.name), false);
                }
            }
            Action::AddBeside(id, beside, slot) => {
                if self.workspaces.store.add(id, slot) {
                    self.place_beside(id, slot, beside);
                    self.save_now(saver::SaveTarget::Workspaces, cx);
                }
            }
            Action::RemoveSlot(id, slot) => {
                self.workspaces.store.remove_slot(id, slot);
                self.save_now(saver::SaveTarget::Workspaces, cx);
            }
            Action::ExportCustom(id) => {
                let (message, error) = match self.workspaces.store.export(id) {
                    Ok(code) => {
                        let note = veyveytool_core::share::size_note(&code);
                        cx.write_to_clipboard(ClipboardItem::new_string(code));
                        (format!("Copied workspace share code · {note}"), false)
                    }
                    Err(error) => (format!("{error:#}"), true),
                };
                self.set_status(message, error);
            }
            Action::ImportCustom => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                if Self::is_look(&text) {
                    return self.add_look(&text, cx);
                }
                match self.workspaces.store.import(&text) {
                    Ok(id) => {
                        self.workspaces.open = Some(id);
                        self.save_now(saver::SaveTarget::Workspaces, cx);
                        self.feedback.status = "Imported workspace".into();
                    }
                    Err(error) => self.set_status(format!("Import workspace: {error:#}"), true),
                }
            }
            Action::EditImage(id) => self.choose_image(id, window, cx),
            Action::ConfirmImage(id) => self.confirm_workspace_image(id, cx),
            Action::PasteImage(id) => self.paste_workspace_image(id, cx),
            Action::ClearImage(id) => {
                self.workspaces.image_edit = None;
                if let Some(workspace) = self.workspaces.store.get_mut(id) {
                    workspace.image = None;
                }
                self.save_now(saver::SaveTarget::Workspaces, cx);
            }
            Action::CanvasMode(id, on) => {
                if let Some(workspace) = self.workspaces.store.get_mut(id) {
                    workspace.canvas.enabled = on;
                }
                self.schedule_custom_save(cx);
            }
            Action::CanvasZoom(id, factor) => {
                if factor <= 0. {
                    let zoom = self.workspaces.store.get(id).map_or(1., |w| w.canvas.zoom);
                    self.canvas_zoom(id, 1. / zoom, None);
                } else {
                    self.canvas_zoom(id, factor, None);
                }
                self.schedule_custom_save(cx);
            }
            Action::MoveWorkspace(id, by) => {
                let entries = &mut self.workspaces.store.entries;
                if let Some(index) = entries.iter().position(|w| w.id == id)
                    && move_entry_by(entries, index, by)
                {
                    self.save_now(saver::SaveTarget::Workspaces, cx);
                }
            }
            Action::PanePicker(id) => {
                let items = self.pane_items(id);
                self.open_picker(items, "Add a pane to this workspace…", window, cx);
            }
            Action::WorkspacePicker => {
                let mut items = self.workspace_items();
                items.push(PickItem {
                    title: "New workspace".into(),
                    detail: format!("For {}", self.context().game),
                    action: Action::NewCustom,
                    game: None,
                });
                self.open_picker(items, "Open a workspace…", window, cx);
            }
            Action::SetWorkspaceGame(id, game) => {
                if let Some(workspace) = self.workspaces.store.get_mut(id) {
                    workspace.game = game.map(|g| veyveytool_core::route::game_id(g).into());
                }
                self.save_now(saver::SaveTarget::Workspaces, cx);
            }
            Action::ResetAppIcon => self.reset_app_icon(),
            _ => {}
        }
    }

    /// A workspace for `game`, whose panes go anywhere.
    fn new_workspace(&mut self, game: Game) -> u64 {
        let game = veyveytool_core::route::game_id(game);
        let id = self.workspaces.store.create(Some(game.into()));
        if let Some(workspace) = self.workspaces.store.get_mut(id) {
            workspace.canvas.enabled = true;
        }
        id
    }

    /// Ask first; a second click deletes it.
    fn delete_workspace(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspaces.open != Some(id) {
            // From the sidebar menu: show the workspace being deleted first.
            self.action(Action::OpenCustom(id), window, cx);
        }
        if self.workspaces.confirm_delete == Some(id) {
            self.workspaces.store.remove(id);
            self.workspaces.notes.remove(&id);
            self.forget_icon(&icons::workspace(id), cx);
            self.workspaces.open = None;
            self.workspaces.confirm_delete = None;
            self.save_now(saver::SaveTarget::Workspaces, cx);
            self.feedback.status = "Deleted workspace".into();
        } else {
            self.workspaces.confirm_delete = Some(id);
            self.feedback.status = "Click delete again to remove this workspace".into();
        }
    }

    fn add_slot(
        &mut self,
        id: u64,
        slot: veyveytool_core::custom::Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspaces.store.add(id, slot) {
            if self
                .workspaces
                .store
                .get(id)
                .is_some_and(|w| w.canvas.enabled)
            {
                self.place_new_pane(id, slot);
            }
            self.save_now(saver::SaveTarget::Workspaces, cx);
            if slot == veyveytool_core::custom::Slot::Saves {
                self.saves.has_keys = true;
                window.focus(&self.ui.focus, cx);
            }
        } else {
            self.feedback.status = "That pane is already in this workspace".into();
        }
    }

    fn confirm_workspace_image(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some((_, raw)) = self.workspaces.image_edit.take() else {
            return;
        };
        let home = std::env::var_os("HOME");
        let Some(expanded) = expand_user_path(&raw, home.as_deref()) else {
            self.feedback.status = "Enter the path to an image file".into();
            return;
        };
        if !expanded.is_file() {
            self.set_status(format!("No image at {}", expanded.display()), true);
            self.workspaces.image_edit = Some((id, raw.trim().trim_matches('"').to_owned()));
        } else {
            self.use_image(id, expanded, cx);
        }
    }

    fn paste_workspace_image(&mut self, id: u64, cx: &mut Context<Self>) {
        let item = cx.read_from_clipboard();
        let image = item.as_ref().and_then(|item| {
            item.entries().iter().find_map(|entry| match entry {
                ClipboardEntry::Image(image) => Some(image.clone()),
                _ => None,
            })
        });
        let text = item.as_ref().and_then(|item| item.text());
        let saved = match (image, text) {
            (Some(image), _) => veyveytool_core::config::dir().and_then(|dir| {
                let name = if id == APP_ICON {
                    "app-icon".into()
                } else {
                    format!("workspace-{id}")
                };
                let path = dir
                    .join("icons")
                    .join(format!("{name}.{}", image.format().extension()));
                std::fs::create_dir_all(dir.join("icons"))?;
                std::fs::write(&path, image.bytes())?;
                Ok(path)
            }),
            (None, Some(text)) => {
                let path = PathBuf::from(text.trim().trim_matches('"'));
                if path.is_file() {
                    Ok(path)
                } else {
                    Err(anyhow::anyhow!("Copy an image or an image file path first"))
                }
            }
            (None, None) => Err(anyhow::anyhow!("Copy an image or an image file path first")),
        };
        match saved {
            Ok(path) => {
                self.workspaces.image_edit = None;
                self.use_image(id, path, cx);
            }
            Err(error) => self.set_status(format!("{error:#}"), true),
        }
    }

    /// Asks for an image file with the system's dialog, or for its path if
    /// there's no such dialog.
    fn choose_image(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose an image".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = picker.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            let path = path.to_string_lossy().into_owned();
                            this.workspaces.image_edit = Some((id, path));
                            this.confirm_workspace_image(id, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => {
                        let workspace = this.workspaces.store.get(id);
                        let current = workspace.and_then(|w| w.image.clone());
                        this.workspaces.image_edit = Some((id, current.unwrap_or_default()));
                        this.focus_after_menu(Field::ImagePath(id), window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reset_app_icon(&mut self) {
        if let Ok(dir) = veyveytool_core::config::dir() {
            for entry in std::fs::read_dir(dir.join("icons"))
                .into_iter()
                .flatten()
                .flatten()
            {
                if entry.file_name().to_string_lossy().starts_with("app-icon.") {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        self.ui.app_icon = default_app_icon();
        self.feedback.status = "Restored the default app icon".into();
    }
}

#[cfg(test)]
mod tests {
    use super::{expand_user_path, move_entry_by};
    use std::ffi::OsStr;
    use std::path::PathBuf;

    #[test]
    fn expand_user_path_trims_quotes_and_expands_tilde() {
        let home = OsStr::new("/home/player");
        assert_eq!(expand_user_path("   ", Some(home)), None);
        assert_eq!(expand_user_path(" \"\" ", Some(home)), None);
        assert_eq!(
            expand_user_path("  \"~/pics/icon.png\"  ", Some(home)),
            Some(PathBuf::from("/home/player/pics/icon.png"))
        );
        assert_eq!(
            expand_user_path("~/pics/icon.png", None),
            Some(PathBuf::from("~/pics/icon.png"))
        );
        assert_eq!(
            expand_user_path("/tmp/a.png", Some(home)),
            Some(PathBuf::from("/tmp/a.png"))
        );
    }

    #[test]
    fn move_entry_by_reorders_within_bounds_only() {
        let mut items = vec!["a", "b", "c"];
        assert!(!move_entry_by(&mut items, 0, -1));
        assert!(!move_entry_by(&mut items, 2, 1));
        assert_eq!(items, vec!["a", "b", "c"]);

        assert!(move_entry_by(&mut items, 0, 2));
        assert_eq!(items, vec!["b", "c", "a"]);

        assert!(move_entry_by(&mut items, 2, -1));
        assert_eq!(items, vec!["b", "a", "c"]);
    }
}
