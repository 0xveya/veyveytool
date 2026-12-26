//! What asks for a name, a search, a path or a confirmation: the row or the
//! details it's about, or else a bar above the tree. And what happens with the
//! answer.
use super::{
    view::{counted, shown_name},
    *,
};
use std::ops::Range;

/// What a chosen file or folder is for.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) enum PathFor {
    Relocate(String),
    ImportFolder,
    SaveFile(Option<GameId>),
    Splits,
    /// A page for the overlay.
    Page,
}

impl PathFor {
    fn is_folder(&self) -> bool {
        matches!(self, Self::Relocate(_) | Self::ImportFolder)
    }

    fn answer(&self) -> &'static str {
        match self {
            Self::SaveFile(_) => "Choose",
            Self::Page => "Add",
            _ => "Import",
        }
    }
}

/// Where something is asked.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Place {
    /// In a bar above the tree.
    #[default]
    Bar,
    /// In the row of this entry.
    Row(EntryId),
    /// In the details of the selected entry.
    Details,
}

/// What's asked for.
#[derive(Clone, Debug)]
pub(in crate::app) enum Prompt {
    Rename(EntryId),
    NewFolder(Parent),
    Search {
        from: Option<EntryId>,
    },
    NewGame(PathBuf),
    RenameGame(GameId),
    NewProfile(GameId),
    RenameProfile(ProfileId),
    Replace(EntryId),
    Delete(Vec<EntryId>),
    DeleteGame(GameId),
    DeleteProfile(ProfileId),
    NewRun,
    RenameRun(String),
    /// Which attempt of a run this is.
    Attempt(String),
    /// Where each hit is sent.
    HitAddress,
    /// Who the hits sent there are from.
    HitUser,
    DeleteRun(String),
    /// Asked if the system has no file dialog.
    Path(PathFor),
}

impl Prompt {
    /// Whether what it's about is still what the tab shows.
    pub(super) fn applies(&self, view: &View) -> bool {
        match self {
            Self::Rename(entry) | Self::Replace(entry) => view.node(*entry).is_some(),
            Self::Delete(entries) => entries.iter().all(|entry| view.node(*entry).is_some()),
            Self::NewFolder(Parent::Folder(folder)) => view.node(*folder).is_some(),
            Self::NewFolder(Parent::Profile(profile)) => view.profile == Some(*profile),
            // These name what they're about, which needn't be open.
            Self::RenameProfile(profile) | Self::DeleteProfile(profile) => {
                view.profiles.iter().any(|row| row.id == *profile)
            }
            Self::RenameGame(game) | Self::DeleteGame(game) => {
                view.games.iter().any(|row| row.id == *game)
            }
            Self::NewProfile(game) => view.game == Some(*game),
            Self::Search { .. }
            | Self::NewGame(_)
            | Self::NewRun
            | Self::RenameRun(_)
            | Self::Attempt(_)
            | Self::HitAddress
            | Self::HitUser
            | Self::DeleteRun(_)
            | Self::Path(_) => true,
        }
    }

    /// The entry to ask it at, of those it's about.
    fn entry(&self, selected: Option<EntryId>) -> Option<EntryId> {
        match self {
            Self::Rename(entry) | Self::Replace(entry) => Some(*entry),
            Self::Delete(entries) => selected
                .filter(|selected| entries.contains(selected))
                .or(entries.first().copied()),
            _ => None,
        }
    }

    pub(super) fn is_text(&self) -> bool {
        !matches!(
            self,
            Self::Replace(_)
                | Self::Delete(_)
                | Self::DeleteGame(_)
                | Self::DeleteProfile(_)
                | Self::DeleteRun(_)
        )
    }

    fn deletes(&self) -> bool {
        matches!(
            self,
            Self::Delete(_) | Self::DeleteGame(_) | Self::DeleteProfile(_) | Self::DeleteRun(_)
        )
    }

    /// Why this text can't be the answer.
    fn problem(&self, text: &str) -> Option<String> {
        match self {
            Self::Search { .. } => None,
            Self::Path(wanted) => {
                let path = veyveytool_saves::paths::typed(text);
                let (there, what) = if wanted.is_folder() {
                    (path.is_dir(), "folder")
                } else {
                    (path.is_file(), "file")
                };
                (!there).then(|| format!("No {what} at {}", path.display()))
            }
            Self::Attempt(_) => {
                let is_number = text.trim().parse::<u32>().is_ok_and(|attempt| attempt > 0);
                (!is_number).then(|| "Use a number from 1".to_owned())
            }
            Self::HitAddress if text.trim().is_empty() => None,
            Self::HitAddress => {
                (veyveytool_hit_post::check(text.trim()).err()).map(|error| error.to_string())
            }
            Self::HitUser => None,
            _ if self.is_text() => veyveytool_saves::validate_name(text.trim())
                .err()
                .map(|error| error.to_string()),
            _ => None,
        }
    }

    /// The question for where the name of what it's about can be seen.
    fn short_question(&self, view: &View) -> String {
        match self {
            Self::Replace(_) => "Replace with the game's save?".to_owned(),
            Self::Delete(entries) if entries.len() == 1 => match count_inside(entries[0], view) {
                0 => "Delete?".to_owned(),
                inside => format!("Delete with {} in it?", counted(inside, "entry", "entries")),
            },
            _ => self.question(view, &veyveytool_runs::Runs::default()).0,
        }
    }

    /// What the bar asks, and what the button that says yes is called.
    fn question(&self, view: &View, runs: &veyveytool_runs::Runs) -> (String, &'static str) {
        match self {
            Self::Rename(_) | Self::RenameGame(_) | Self::RenameProfile(_) | Self::RenameRun(_) => {
                ("Rename".to_owned(), "Rename")
            }
            Self::Attempt(_) => ("Number of this attempt".to_owned(), "Change"),
            Self::HitAddress => ("Send each hit to".to_owned(), "Set"),
            Self::HitUser => ("Name sent with the hits".to_owned(), "Set"),
            Self::NewFolder(_) => ("New folder".to_owned(), "Create"),
            Self::NewProfile(_) => ("New profile".to_owned(), "Create"),
            Self::NewRun => ("New run".to_owned(), "Create"),
            Self::NewGame(_) => ("Name of the game".to_owned(), "Add"),
            Self::Search { .. } => ("Search".to_owned(), "Find"),
            Self::Path(wanted) if wanted.is_folder() => {
                ("Path of the folder".to_owned(), wanted.answer())
            }
            Self::Path(wanted) => ("Path of the file".to_owned(), wanted.answer()),
            Self::Replace(save) => (
                format!(
                    "Replace {} with the game's current save?",
                    name_of(*save, view)
                ),
                "Replace",
            ),
            Self::Delete(entries) => (delete_question(entries, view), "Delete"),
            Self::DeleteGame(game) => (
                format!(
                    "Delete {} with all its profiles and saves?",
                    (view.games.iter())
                        .find(|row| row.id == *game)
                        .map_or("the game", |row| &row.name)
                ),
                "Delete",
            ),
            Self::DeleteRun(key) => (
                format!(
                    "Delete {}? Its saves stay.",
                    runs.get(key).map_or("the run", |run| &run.name)
                ),
                "Delete",
            ),
            Self::DeleteProfile(profile) => (
                format!(
                    "Delete {} with its {}?",
                    (view.profiles.iter())
                        .find(|row| row.id == *profile)
                        .map_or("the profile", |row| &row.name),
                    counted(view.saves_in(*profile), "save", "saves")
                ),
                "Delete",
            ),
        }
    }
}

fn name_of(entry: EntryId, view: &View) -> String {
    view.node(entry)
        .map(|node| node.name.clone())
        .unwrap_or_default()
}

fn count_inside(entry: EntryId, view: &View) -> usize {
    view.position(entry)
        .map_or(0, |index| view.nodes[index].end - index - 1)
}

/// Says how much goes, also when a folder and something in it are both listed.
fn delete_question(entries: &[EntryId], view: &View) -> String {
    match entries {
        [entry] => {
            let inside = count_inside(*entry, view);
            let with = if inside > 0 {
                format!(" and {} in it", counted(inside, "entry", "entries"))
            } else {
                String::new()
            };
            format!("Delete {}{with}?", name_of(*entry, view))
        }
        entries => {
            let mut covered = std::collections::HashSet::new();
            let (mut folders, mut saves) = (0usize, 0usize);
            for entry in entries {
                if let Some(index) = view.position(*entry) {
                    for node in &view.nodes[index..view.nodes[index].end] {
                        if covered.insert(node.id) {
                            if node.is_folder {
                                folders += 1;
                            } else {
                                saves += 1;
                            }
                        }
                    }
                }
            }
            match (folders, saves) {
                (0, s) => format!("Delete {}?", counted(s, "save", "saves")),
                (f, 0) => format!("Delete {}?", counted(f, "folder", "folders")),
                (f, s) => format!(
                    "Delete {} ({})?",
                    counted(f, "folder", "folders"),
                    counted(s, "save", "saves")
                ),
            }
        }
    }
}

/// The part of a name that's selected when renaming starts.
fn name_range(name: &str, is_save: bool, cursor: RenameCursor) -> Range<usize> {
    let end = match name.rfind('.') {
        Some(dot) if is_save && dot > 0 => dot,
        _ => name.len(),
    };
    match cursor {
        RenameCursor::BeforeExt => 0..end,
        RenameCursor::Start if is_save => 0..0,
        RenameCursor::End if is_save => name.len()..name.len(),
        _ => 0..end,
    }
}

impl Desktop {
    /// Ask in the Hits tab.
    pub(in crate::app) fn ask_for_hits(
        &mut self,
        prompt: Prompt,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask(prompt, text, window, cx);
        self.saves.for_hits = true;
    }

    pub(super) fn ask(
        &mut self,
        prompt: Prompt,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Below 80 ms a menu that was just closed would take the focus back.
        let is_text = prompt.is_text();
        let tree = &self.saves.tree;
        let entry = (prompt.entry(tree.selected)).filter(|_| self.open_run().is_none());
        let at = entry.and_then(|entry| {
            let index = self.saves.view.position(entry)?;
            Some((entry, tree.rows.iter().position(|row| *row == index)?))
        });
        self.saves.asked = at.map_or(Place::Bar, |(entry, _)| Place::Row(entry));
        if let (Some((_, row)), Some(scroll)) = (at, self.ui.lists.get("saves")) {
            scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        self.saves.text = text.to_owned();
        self.saves.prompt = Some(prompt);
        self.saves.for_hits = false;
        if is_text {
            self.focus_field(Field::Saves, window, cx);
            self.focus_after_menu(Field::Saves, window, cx);
        } else {
            window.focus(&self.ui.focus, cx);
        }
        cx.notify();
    }

    /// Whether a delayed focus is still for the prompt that asked for it.
    pub(in crate::app) fn save_prompt_is_text(&self) -> bool {
        self.saves.prompt.as_ref().is_some_and(Prompt::is_text)
    }

    /// The part of a name to select for renaming: all but the extension.
    pub(in crate::app) fn save_name_range(&self) -> Range<usize> {
        let is_save = match self.saves.prompt {
            Some(Prompt::Rename(entry)) => {
                (self.saves.view.node(entry)).is_some_and(|node| !node.is_folder)
            }
            _ => false,
        };
        name_range(&self.saves.text, is_save, self.saves.config.rename_cursor)
    }

    pub(in crate::app) fn save_text_changed(&mut self, text: String) {
        self.saves.text = text;
        if let Some(Prompt::Search { from }) = self.saves.prompt
            && self.saves.config.incremental_search
        {
            let view = self.saves.view.clone();
            let found = self
                .saves
                .tree
                .search(&view, &self.saves.text, from, false)
                .or(from);
            if let Some(found) = found {
                self.saves.tree.select(&view, found);
                if let (Some(row), Some(scroll)) =
                    (self.saves.tree.row(), self.ui.lists.get("saves"))
                {
                    scroll.scroll_to_item(row, ScrollStrategy::Nearest);
                }
            }
        }
    }

    pub(super) fn answer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use veyveytool_saves::Request as Do;
        let problem = (self.saves.prompt.as_ref()).and_then(|p| p.problem(&self.saves.text));
        if let Some(problem) = problem {
            self.set_status(problem, true);
            return;
        }
        let Some(prompt) = self.saves.prompt.take() else {
            return;
        };
        let text = std::mem::take(&mut self.saves.text);
        window.focus(&self.ui.focus, cx);
        if let Prompt::Path(wanted) = prompt {
            return self.path_chosen(wanted, veyveytool_saves::paths::typed(&text), cx);
        }
        let return_to = self.saves.return_to.take();
        let request = match prompt {
            Prompt::Path(_) => unreachable!(),
            Prompt::Search { from } => return self.finish_search(text, from, cx),
            Prompt::Rename(entry) => Do::Rename(entry, text),
            Prompt::NewFolder(parent) => Do::CreateFolder(parent, text),
            Prompt::NewGame(file) => Do::CreateGame(text, file),
            Prompt::RenameGame(game) => Do::RenameGame(game, text),
            Prompt::NewProfile(_) => Do::CreateProfile(text),
            Prompt::RenameProfile(profile) => Do::RenameProfile(profile, text),
            Prompt::Replace(save) => {
                Do::Replace(save, self.describe_game(self.saves_game(), false, cx))
            }
            Prompt::NewRun => {
                let name = text.trim().to_owned();
                self.add_runs(vec![veyveytool_runs::Run::new(&name, [])], cx);
                if let Some(to) = return_to {
                    self.reopen_window(to.selecting(name), window, cx);
                }
                return;
            }
            Prompt::RenameRun(key) => {
                let name = text.trim().to_owned();
                self.rename_run(&key, name.clone(), cx);
                if let Some(to) = return_to {
                    self.reopen_window(to.selecting(name), window, cx);
                }
                return;
            }
            Prompt::Attempt(key) => return self.set_attempt(&key, &text, cx),
            Prompt::HitAddress => {
                return self.set_sending(|to| text.trim().clone_into(&mut to.address), cx);
            }
            Prompt::HitUser => {
                return self.set_sending(|to| text.trim().clone_into(&mut to.user), cx);
            }
            Prompt::DeleteRun(key) => {
                self.delete_run(&key, cx);
                if let Some(to) = return_to {
                    self.reopen_window(to, window, cx);
                }
                return;
            }
            Prompt::Delete(entries) => Do::Delete(entries),
            Prompt::DeleteGame(game) => Do::DeleteGame(game),
            Prompt::DeleteProfile(profile) => Do::DeleteProfile(profile),
        };
        if let Some(mut to) = return_to {
            if let Do::CreateGame(name, _)
            | Do::RenameGame(_, name)
            | Do::CreateProfile(name)
            | Do::RenameProfile(_, name) = &request
            {
                to = to.selecting(name.clone());
            }
            self.saves.reopen_after_view = Some(to);
        }
        self.saves.send(request);
    }

    /// Go to what was searched for, or back to where the search began.
    fn finish_search(&mut self, text: String, from: Option<EntryId>, cx: &mut Context<Self>) {
        if text.is_empty() {
            return self.selected_save(cx);
        }
        let view = self.saves.view.clone();
        if let Some(found) = self.saves.tree.search(&view, &text, from, false) {
            self.saves.tree.select(&view, found);
            self.saves.searched = text;
            self.selected_save(cx);
            self.auto_mark_selected();
            return;
        }
        if let Some(from) = from {
            self.saves.tree.select(&view, from);
            self.selected_save(cx);
        }
        self.set_status(format!("Pattern not found: {text}"), true);
    }

    pub(super) fn choose_path(&mut self, wanted: PathFor, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: !wanted.is_folder(),
            directories: wanted.is_folder(),
            multiple: false,
            prompt: Some(wanted.answer().into()),
        });
        cx.spawn(async move |this, cx| {
            let result = picker.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                        Some(path) => this.path_chosen(wanted, path, cx),
                        None => this.reopen_if_returning(cx),
                    },
                    Ok(Ok(None)) => this.reopen_if_returning(cx),
                    _ => {
                        // The path is typed instead, in the bar of the tab.
                        this.go(Location {
                            tab: if this.saves.for_hits {
                                Tab::Hits
                            } else {
                                Tab::Saves
                            },
                            context: this.context(),
                        });
                        this.saves.text = String::new();
                        this.saves.prompt = Some(Prompt::Path(wanted));
                        this.saves.asked = Place::Bar;
                        this.ui.focus_request = Some(Field::Saves);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reopen_if_returning(&mut self, cx: &mut Context<Self>) {
        if let Some(to) = self.saves.return_to.take() {
            let desktop = cx.entity();
            let window = self.ui.main_window;
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    desktop.update(cx, |this, cx| this.reopen_window(to, window, cx));
                });
            });
        }
    }

    pub(super) fn choose_save_file(&mut self, game: Option<GameId>, cx: &mut Context<Self>) {
        self.choose_path(PathFor::SaveFile(game), cx);
    }

    fn path_chosen(&mut self, wanted: PathFor, path: PathBuf, cx: &mut Context<Self>) {
        use veyveytool_saves::Request as Do;
        match wanted {
            PathFor::Relocate(source) => {
                self.saves.return_to = None;
                self.saves.send(Do::Relocate(source, path));
            }
            PathFor::ImportFolder => {
                self.saves.return_to = None;
                self.saves.send(Do::ImportFolder(path));
            }
            PathFor::Splits => {
                self.saves.return_to = None;
                self.splits_chosen(&path, cx);
            }
            PathFor::Page => {
                self.saves.return_to = None;
                self.add_designs(vec![path], cx);
            }
            PathFor::SaveFile(Some(game)) => {
                finish_return_to(
                    &mut self.saves.return_to,
                    &mut self.saves.reopen_after_view,
                    None,
                );
                self.saves.send(Do::SetSaveFile(game, path));
            }
            PathFor::SaveFile(None) => {
                // Two games' saves can only be told apart by where they are.
                let known = veyveytool_saves::games::matching(&path);
                let games = &self.saves.view.games;
                match known[..] {
                    [known] if !games.iter().any(|g| g.name == known.folder_name()) => {
                        let name = known.folder_name();
                        finish_return_to(
                            &mut self.saves.return_to,
                            &mut self.saves.reopen_after_view,
                            Some(name.clone()),
                        );
                        self.saves.send(Do::CreateGame(name, path));
                    }
                    _ => {
                        self.saves.text = String::new();
                        self.saves.prompt = Some(Prompt::NewGame(path));
                        self.saves.asked = Place::Bar;
                        self.ui.focus_request = Some(Field::Saves);
                    }
                }
            }
        }
    }

    /// Where the prompt is asked now: rows and details can go away.
    pub(super) fn asked_at(&self, has_details: bool) -> Option<Place> {
        let prompt = (self.saves.prompt.as_ref()).filter(|_| !self.saves.for_hits)?;
        let tree = &self.saves.tree;
        let is_there = match self.saves.asked {
            Place::Bar => true,
            Place::Row(entry) => {
                self.open_run().is_none()
                    && (self.saves.view.position(entry))
                        .is_some_and(|index| tree.rows.contains(&index))
            }
            Place::Details => {
                has_details
                    && tree.selected.is_some()
                    && prompt.entry(tree.selected) == tree.selected
            }
        };
        Some(if is_there {
            self.saves.asked
        } else {
            Place::Bar
        })
    }

    /// The buttons that answer the prompt, small enough for a row if it's in
    /// one.
    pub(super) fn answer_buttons(
        &self,
        prompt: &Prompt,
        in_row: bool,
        cx: &Context<Self>,
    ) -> [Button; 2] {
        let (_, answer) = prompt.question(&self.saves.view, &self.saves.runs);
        let button = |id: &'static str, text, action| {
            let button = self.button(id, text, Action::Saves(action), true, cx);
            if in_row {
                button.xsmall()
            } else {
                button.small()
            }
        };
        let confirm = button("saves-confirm", answer, SavesAction::Confirm);
        [
            if prompt.deletes() {
                confirm.danger()
            } else {
                confirm.primary()
            },
            button("saves-cancel", "Cancel", SavesAction::Cancel).ghost(),
        ]
    }

    /// What takes the place of the name in the row or the details that ask
    /// for a new one.
    pub(super) fn name_input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Input {
        let text = self.saves.text.clone();
        self.input(self.context(), Field::Saves, text, "", window, cx)
            .small()
    }

    /// What the row of an entry asks, after its icon, and the entry.
    pub(super) fn row_question(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(EntryId, AnyElement)> {
        let Place::Row(entry) = self.asked_at(false)? else {
            return None;
        };
        let prompt = self.saves.prompt.clone()?;
        let view = self.saves.view.clone();
        let input = (prompt.is_text()).then(|| self.name_input(window, cx));
        let buttons = self.answer_buttons(&prompt, true, cx);
        let asks = row().flex_1().gap_2();
        let asks = match input {
            Some(input) => asks.child(div().flex_1().min_w_0().max_w(dp(420.)).child(input)),
            None => {
                let node = view.node(entry)?;
                asks.child(label(shown_name(node, &self.saves.config)).truncate())
                    .child(
                        label(prompt.short_question(&view))
                            .flex_shrink_0()
                            .font_weight(FontWeight::MEDIUM),
                    )
            }
        };
        Some((entry, asks.children(buttons).into_any_element()))
    }

    /// What the details ask in the place of their buttons.
    pub(super) fn details_question(&self, cx: &Context<Self>) -> Option<Div> {
        let prompt = self.saves.prompt.as_ref()?;
        let [confirm, cancel] = self.answer_buttons(prompt, false, cx);
        Some(
            column()
                .gap_2()
                .when(!prompt.is_text(), |this| {
                    this.child(label(prompt.short_question(&self.saves.view)))
                })
                .child(row().gap_2().justify_end().child(cancel).child(confirm)),
        )
    }

    /// The bar above the tree that asks for what no row or details do.
    pub(in crate::app) fn prompt_bar(
        &mut self,
        for_hits: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let prompt = (self.saves.prompt.clone()).filter(|_| self.saves.for_hits == for_hits)?;
        let view = self.saves.view.clone();
        let (question, _) = prompt.question(&view, &self.saves.runs);
        let is_text = prompt.is_text();
        let search_miss = matches!(prompt, Prompt::Search { .. })
            && !self.saves.text.is_empty()
            && self
                .saves
                .tree
                .search(&view, &self.saves.text, None, false)
                .is_none();
        let mut bar = row()
            .flex_shrink_0()
            .flex_wrap()
            .min_h(dp(ROW_HEIGHT))
            .px_4()
            .py_2()
            .gap_3()
            .border_b_1()
            .border_color(BORDER.rgb())
            .bg(SURFACE.rgb())
            .child(if is_text {
                muted(question).flex_shrink_0()
            } else {
                label(question).flex_1().min_w(dp(140.))
            });
        if is_text {
            let text = self.saves.text.clone();
            let input = self.input(self.context(), Field::Saves, text, "", window, cx);
            let danger = Theme::global(cx).danger;
            bar = bar.child(div().flex_1().min_w(dp(120.)).child(
                input.small().when(search_miss, |input| {
                    input.suffix(label("0 matches").text_size(dp(12.)).text_color(danger))
                }),
            ));
        }
        let buttons = self.answer_buttons(&prompt, false, cx);
        Some(bar.children(buttons).into_any_element())
    }
}

/// Moves a pending picker return into `reopen_after_view`, clearing `return_to`
/// so a later unrelated prompt cannot reopen the window.
fn finish_return_to(
    return_to: &mut Option<ReturnTo>,
    reopen_after_view: &mut Option<ReturnTo>,
    selecting: Option<String>,
) {
    *reopen_after_view = return_to.take().map(|to| match selecting {
        Some(row) => to.selecting(row),
        None => to,
    });
}

#[cfg(test)]
mod tests {
    use super::{PathFor, Prompt, RenameCursor, finish_return_to, fixture::Library, name_range};
    use crate::app::saves::{List, windows::ReturnTo};
    use veyveytool_runs::Runs;

    #[test]
    fn deleting_says_how_much_goes() {
        let mut library = Library::new();
        let folder = library.folder("Any%");
        let inside = library.save(Some(folder), "a");
        library.save(Some(folder), "b");
        let [single, other] = ["c", "d"].map(|name| library.save(None, name));
        let empty = library.folder("Empty");
        let view = library.view();
        let ask = |entries: &[_]| {
            let (question, answer) =
                Prompt::Delete(entries.to_vec()).question(&view, &Runs::default());
            assert_eq!(answer, "Delete");
            question
        };
        assert_eq!(ask(&[single]), "Delete c?");
        assert_eq!(ask(&[folder]), "Delete Any% and 2 entries in it?");
        assert_eq!(ask(&[empty]), "Delete Empty?");
        assert_eq!(ask(&[single, other]), "Delete 2 saves?");
        // What's in the folder goes once.
        assert_eq!(ask(&[folder, inside, single]), "Delete 1 folder (3 saves)?");
        assert_eq!(ask(&[inside, folder]), "Delete 1 folder (2 saves)?");
    }

    #[test]
    fn a_question_is_asked_at_what_it_is_about() {
        let mut library = Library::new();
        let folder = library.folder("Any%");
        library.save(Some(folder), "a");
        let [one, two] = ["b", "c"].map(|name| library.save(None, name));
        let view = library.view();
        let both = Prompt::Delete(vec![one, two]);
        assert_eq!(both.entry(Some(two)), Some(two));
        assert_eq!(both.entry(Some(folder)), Some(one));
        assert_eq!(Prompt::Rename(one).entry(Some(two)), Some(one));
        assert_eq!(Prompt::NewRun.entry(Some(two)), None);
        // The name is there already.
        let short = |entries: &[_]| Prompt::Delete(entries.to_vec()).short_question(&view);
        assert_eq!(short(&[one]), "Delete?");
        assert_eq!(short(&[folder]), "Delete with 1 entry in it?");
        assert_eq!(short(&[one, two]), "Delete 2 saves?");
    }

    #[test]
    fn a_prompt_ends_with_what_it_is_about() {
        let mut library = Library::new();
        let save = library.save(None, "a");
        let game = library.view().game.unwrap();
        let prompts = [
            Prompt::Rename(save),
            Prompt::Delete(vec![save]),
            Prompt::Search { from: Some(save) },
        ];
        let applies = |library: &Library| {
            let view = library.view();
            prompts.each_ref().map(|prompt| prompt.applies(&view))
        };
        assert_eq!(applies(&library), [true, true, true]);
        library.organizer.delete(vec![save]).unwrap();
        assert_eq!(applies(&library), [false, false, true]);
        assert!(Prompt::DeleteGame(game).applies(&library.view()));
        library.organizer.delete_game(game).unwrap();
        assert!(!Prompt::DeleteGame(game).applies(&library.view()));
    }

    #[test]
    fn answers_are_checked_before_they_are_used() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("splits.json");
        std::fs::write(&file, "{}").unwrap();
        let (dir, file) = (dir.path().to_str().unwrap(), file.to_str().unwrap());
        let folder = Prompt::Path(PathFor::ImportFolder);
        assert_eq!(folder.problem(dir), None);
        assert_eq!(folder.problem(file), Some(format!("No folder at {file}")));
        let splits = Prompt::Path(PathFor::Splits);
        assert_eq!(splits.problem(&format!(" \"{file}\" ")), None);
        assert_eq!(splits.problem(dir), Some(format!("No file at {dir}")));
        assert!(Prompt::NewRun.problem("  ").is_some());
        assert_eq!(Prompt::NewRun.problem(" Any% "), None);
        // Nothing to find, and nothing that was asked for in words.
        assert_eq!(Prompt::Search { from: None }.problem(""), None);
        assert_eq!(Prompt::DeleteRun("key".into()).problem(""), None);
    }

    #[test]
    fn renaming_selects_all_but_the_extension() {
        use RenameCursor::{BeforeExt, End, Start};
        assert_eq!(name_range("a.b.sl2", true, BeforeExt), 0..3);
        assert_eq!(name_range(".sl2", true, BeforeExt), 0..4);
        assert_eq!(name_range("", true, BeforeExt), 0..0);
        // A folder has none, whatever its name.
        assert_eq!(name_range("v1.0", false, BeforeExt), 0..4);
        assert_eq!(name_range("a.sl2", true, Start), 0..0);
        assert_eq!(name_range("a.sl2", true, End), 5..5);
        assert_eq!(name_range("v1.0", false, End), 0..4);
    }

    #[test]
    fn choosing_a_save_file_clears_return_to_and_queues_reopen() {
        let mut return_to = Some(ReturnTo::for_test(List::Games));
        let mut reopen = None;
        finish_return_to(&mut return_to, &mut reopen, Some("Elden Ring".into()));
        assert!(return_to.is_none());
        assert_eq!(
            reopen.as_ref().and_then(ReturnTo::selected),
            Some("Elden Ring")
        );

        // Without a pending return, nothing is queued.
        finish_return_to(&mut return_to, &mut reopen, None);
        assert!(return_to.is_none());
        assert!(reopen.is_none());
    }
}
