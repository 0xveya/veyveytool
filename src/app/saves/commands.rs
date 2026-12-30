//! What the tab does for an action, and for each of bawa's commands.
use super::{
    prompt::{Place, Prompt},
    *,
};
use veyveytool_saves::Node;

impl Desktop {
    pub(in crate::app) fn saves_action(
        &mut self,
        action: SavesAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use veyveytool_saves::Request as Do;
        let view = self.saves.view.clone();
        match action {
            SavesAction::Run(command) => return self.saves_command(command, window, cx),
            SavesAction::InDetails(command) => {
                self.saves_command(command, window, cx);
                if self.saves.prompt.is_some() {
                    self.saves.asked = Place::Details;
                }
            }
            SavesAction::LockSaves(entries, on) => {
                let saves: Vec<_> = (entries.iter().copied())
                    .filter(|entry| view.node(*entry).is_some_and(|node| !node.is_folder))
                    .collect();
                self.edit_entries(&saves, &[Edit::ReadOnly(on)]);
                // The game has it already.
                if view
                    .active_save
                    .is_some_and(|active| saves.contains(&active))
                {
                    self.saves.send(Do::SetReadOnly(on));
                }
            }
            SavesAction::Load(save) => self.saves.send(Do::Load {
                save,
                mark_active: true,
            }),
            SavesAction::Reveal(entry) => self.reveal_save(entry, window, cx),
            SavesAction::ShowFile => {
                let shown = self.saves.tree.selected.and_then(|entry| view.file(entry));
                if let Some(path) = shown.or_else(|| Some(view.state_dir.clone())) {
                    cx.reveal_path(&path);
                }
            }
            SavesAction::Game(game) => self.saves.send(Do::SetGame(game)),
            SavesAction::Profile(profile) => {
                self.saves.auto_mark_next_profile = true;
                self.saves.send(Do::SetProfile(profile));
            }
            SavesAction::AddGame(name, file) => self.saves.send(Do::CreateGame(name, file)),
            SavesAction::ChooseFile(game) => self.choose_save_file(game, cx),
            SavesAction::UseFile(game, file) => self.saves.send(Do::SetSaveFile(game, file)),
            SavesAction::HideFile(file) => self.hide_game_file(file),
            SavesAction::RenameGame(game) => {
                if let Some(row) = view.games.iter().find(|row| row.id == game) {
                    self.ask(Prompt::RenameGame(game), &row.name, window, cx);
                }
            }
            SavesAction::DeleteGame(game) => {
                self.ask(Prompt::DeleteGame(game), "", window, cx);
            }
            SavesAction::NewProfile => {
                if let Some(game) = view.game {
                    self.ask(Prompt::NewProfile(game), "", window, cx);
                }
            }
            SavesAction::RenameProfile(profile) => {
                if let Some(row) = view.profiles.iter().find(|row| row.id == profile) {
                    self.ask(Prompt::RenameProfile(profile), &row.name, window, cx);
                }
            }
            SavesAction::DeleteProfile(profile) => {
                self.ask(Prompt::DeleteProfile(profile), "", window, cx);
            }
            SavesAction::ChangeIcon(thing) => self.pick_icon(Rc::new([thing]), window, cx),
            SavesAction::Upgrade => self.saves.send(Do::Upgrade),
            SavesAction::Import(action) => self.import_action(action, cx),
            SavesAction::ReadOnly(on) => self.saves.send(Do::SetReadOnly(on)),
            SavesAction::Confirm => self.answer(window, cx),
            SavesAction::Cancel => self.cancel_prompt(window, cx),
            SavesAction::PickLink => {
                let items = self.link_items();
                self.open_picker(items, "Link a place, item, workspace…", window, cx);
            }
            SavesAction::PickSwitch => self.pick_switch(window, cx),
            SavesAction::Edit(entries, edits) => self.edit_entries(&entries, &edits),
            SavesAction::About(extra) => self.saves_extra(extra, window, cx),
            SavesAction::Search(list) => self.open_window(list, true, window, cx),
            SavesAction::PickValue(key) => self.pick_value(&key, window, cx),
            SavesAction::PickFilter => self.pick_filter(window, cx),
            SavesAction::AddFilter(part) => {
                if self.saves.run.is_some() {
                    self.show_run(None, cx);
                }
                self.add_filter(&part);
            }
            SavesAction::ClearFilter => self.filter_saves(String::new()),
            SavesAction::Reread(save) => {
                let describe = self.describe_as(self.saves_game(), false, true, cx);
                if describe.snapshot.is_some() {
                    self.saves.send(Do::Describe(save, describe));
                    // Whatever was in the way before no longer is.
                    self.set_status(String::new(), false);
                } else {
                    self.set_status(self.why_no_details(), true);
                }
            }
            SavesAction::ShowRun(run) => self.show_run(run, cx),
            SavesAction::AddRuns(runs) => {
                self.add_runs(runs.to_vec(), cx);
                self.saves.run_list.editing = false;
            }
            SavesAction::NewRun => self.ask(Prompt::NewRun, "", window, cx),
            SavesAction::ImportSplits => {
                self.saves.for_hits = false;
                self.import_splits(cx);
            }
            SavesAction::RenameRun(key) => {
                if let Some(name) = self.saves.runs.get(&key).map(|run| run.name.clone()) {
                    self.ask(Prompt::RenameRun(key), &name, window, cx);
                }
            }
            SavesAction::DeleteRun(key) => self.ask(Prompt::DeleteRun(key), "", window, cx),
            SavesAction::EditSplits(true) => {
                self.finish_splits(cx);
                self.saves.run_list.editing = true;
            }
            SavesAction::EditSplits(false) => {
                self.finish_splits(cx);
                window.focus(&self.ui.focus, cx);
            }
            SavesAction::PickForSplit => self.pick_for_split(window, cx),
            SavesAction::LoadSplit(step) => match self.run_order() {
                Some(order) => self.saves.send(Do::LoadSplit(order, step)),
                None => self.set_status(
                    "No run is open, and the active save isn't in one".into(),
                    true,
                ),
            },
            SavesAction::Setting(change) => self.change_setting(&change),
            SavesAction::ShowLibrary => cx.reveal_path(&view.state_dir),
            SavesAction::OpenConfig => {
                let path = self.bawa_config();
                match path.filter(|path| path.exists()) {
                    Some(path) => cx.open_with_system(&path),
                    None => self.set_status("bawa has no config.toml yet".into(), false),
                }
            }
            SavesAction::Preferences(preferences) => match preferences.save() {
                Ok(()) => self.saves.preferences = preferences,
                Err(error) => self.set_status(format!("Save settings: {error:#}"), true),
            },
            SavesAction::OpenLink(link) => self.open_save_link(&link, window, cx),
            SavesAction::UndoLoad => self.saves.send(Do::UndoLoad),
            SavesAction::PickNoteLink => self.pick_note_link(window, cx),
            SavesAction::InsertNoteLink(entry, text) => {
                self.insert_note_link(entry, &text, window, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn saves_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use veyveytool_saves::Request as Do;
        let view = self.saves.view.clone();
        let before = self.saves.tree.selected;
        let count = self.saves.count.take();
        if self.saves.run.is_some() && self.run_command(command, count, cx) {
            return;
        }
        // Clears the marks first, then the filter.
        if command == Command::Reset
            && self.saves.tree.marked.is_empty()
            && !self.saves.filter.is_empty()
        {
            self.filter_saves(String::new());
            cx.notify();
            return;
        }
        let tree = &mut self.saves.tree;
        if count.is_some_and(|count| tree.navigate_by(&view, command, count))
            || tree.navigate(&view, command)
        {
            self.selected_save(cx);
            if self.saves.tree.selected != before {
                self.auto_mark_selected();
            }
            cx.notify();
            return;
        }
        let selected = self.commanded(&view);
        if selected.is_none()
            && let Some(save) = self.run_save()
            && matches!(
                command,
                Command::LoadSaveFile
                    | Command::MarkSaveFile
                    | Command::ReplaceSaveFile
                    | Command::Rename
                    | Command::DeleteFile
            )
        {
            // It's in another profile.
            self.saves.send(Do::Reveal(save));
            cx.notify();
            return;
        }
        let save = selected.filter(|node| !node.is_folder).map(|node| node.id);
        match command {
            Command::LoadSaveFile => {
                if let Some(save) = save {
                    self.saves.send(Do::Load {
                        save,
                        mark_active: true,
                    });
                }
            }
            Command::LoadActiveSaveFile => self.saves.send(Do::LoadActive),
            Command::LoadRandomSaveFile => self.saves.send(Do::LoadRandom),
            Command::MarkSaveFile => {
                if let Some(save) = save {
                    self.saves.send(Do::Mark(save));
                }
            }
            Command::ImportSaveFile | Command::ImportSaveFileTopLevel => {
                self.import_save(command == Command::ImportSaveFileTopLevel, cx);
            }
            Command::ReplaceSaveFile => {
                if let Some(save) = save {
                    self.ask(Prompt::Replace(save), "", window, cx);
                }
            }
            Command::Rename => {
                if let Some(node) = selected {
                    let name = self.saves.config.rename_start(&node.name).to_owned();
                    self.ask(Prompt::Rename(node.id), &name, window, cx);
                }
            }
            Command::DeleteFile => {
                let entries = match count {
                    Some(count) if self.saves.run.is_none() => self.saves.tree.from_selected(count),
                    _ => self.saves.targets(),
                };
                if !entries.is_empty() {
                    self.ask(Prompt::Delete(entries), "", window, cx);
                }
            }
            Command::CreateFolder | Command::CreateFolderTopLevel => {
                let top_level = command == Command::CreateFolderTopLevel;
                if let Some(parent) = self.saves.tree.context(&view, top_level) {
                    self.ask(Prompt::NewFolder(parent), "", window, cx);
                }
            }
            Command::MoveEntries | Command::MoveEntriesTopLevel => {
                self.move_marked(command == Command::MoveEntriesTopLevel);
            }
            Command::MoveUp | Command::MoveDown => {
                let up = command == Command::MoveUp;
                if let Some((entry, to)) = self.saves.tree.shift(&view, up, count) {
                    self.saves.send(Do::Move(vec![entry], to));
                }
            }
            Command::EnterSearch => {
                let from = self.saves.tree.selected;
                self.ask(Prompt::Search { from }, "", window, cx);
            }
            Command::RepeatLastSearch | Command::RepeatLastSearchBackward => {
                let backward = command == Command::RepeatLastSearchBackward;
                self.repeat_search(count.unwrap_or(1), backward, cx);
            }
            Command::OpenFuzzyFinder | Command::OpenFuzzyFinderGlobal => {
                let everywhere = command == Command::OpenFuzzyFinderGlobal;
                let items = self.save_items(everywhere);
                self.open_picker(items, "Find a save…", window, cx);
            }
            Command::OpenGameWindow => self.open_window(List::Games, false, window, cx),
            Command::OpenProfileWindow => self.open_window(List::Profiles, false, window, cx),
            Command::ToggleHelp => self.saves.help = !self.saves.help,
            // The tab isn't a program of its own.
            Command::Quit => {}
            _ => {}
        }
        cx.notify();
    }

    fn reveal_save(&mut self, entry: EntryId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.workspaces.open
            && self.has_saves_pane(id)
        {
            if self.panes.zoomed.is_some_and(|(scope, slot)| {
                scope == panes::Scope::Custom(id) && slot != veyveytool_core::custom::Slot::Saves
            }) {
                self.panes.zoomed = None;
            }
            self.saves.has_keys = true;
        } else {
            self.go(Location {
                tab: Tab::Saves,
                context: self.context(),
            });
        }
        self.saves.revealing = Some(entry);
        window.focus(&self.ui.focus, cx);
        self.saves.send(veyveytool_saves::Request::Reveal(entry));
    }

    fn cancel_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Prompt::Search { from }) = self.saves.prompt.take()
            && let Some(from) = from
        {
            let view = self.saves.view.clone();
            self.saves.tree.select(&view, from);
            self.selected_save(cx);
        }
        window.focus(&self.ui.focus, cx);
        if let Some(to) = self.saves.return_to.take() {
            self.reopen_window(to, window, cx);
        }
    }

    /// The highlighted save of the open run.
    fn run_save(&self) -> Option<EntryId> {
        self.open_run()?;
        match self.saves.run_list.row.as_ref()? {
            runs::RunRow::Save { save, .. } => Some(*save),
            runs::RunRow::Split(_) => None,
        }
    }

    /// What a command is for. While a run is open that's its highlighted row,
    /// not a stale selection of the tree in another profile.
    fn commanded<'a>(&self, view: &'a View) -> Option<&'a Node> {
        if self.open_run().is_some() {
            view.node(self.run_save()?)
        } else {
            self.saves.tree.node(view)
        }
    }

    fn import_save(&mut self, top_level: bool, cx: &mut Context<Self>) {
        use veyveytool_saves::Request as Do;
        let view = self.saves.view.clone();
        let describe = self.describe_game(self.saves_game(), true, cx);
        self.saves.send(Do::Import {
            at: self
                .saves
                .tree
                .context(&view, top_level)
                .map(Position::Last),
            describe,
            make_active: false,
        });
    }

    fn move_marked(&mut self, top_level: bool) {
        let view = self.saves.view.clone();
        let tree = &mut self.saves.tree;
        if !tree.marked.is_empty()
            && let Some(to) = tree.destination(&view, top_level)
        {
            let entries = tree.targets(&view);
            tree.marked.clear();
            if let Position::First(Parent::Folder(folder)) = to {
                tree.expanded.insert(folder);
            }
            self.saves
                .send(veyveytool_saves::Request::Move(entries, to));
        }
    }

    /// Go to the match after this one, or the one before, `count` times.
    fn repeat_search(&mut self, count: usize, backward: bool, cx: &mut Context<Self>) {
        let view = self.saves.view.clone();
        let tree = &mut self.saves.tree;
        let mut matched = false;
        for _ in 0..count.min(view.nodes.len()) {
            let found = tree.search(&view, &self.saves.searched, tree.selected, backward);
            let Some(found) = found else {
                break;
            };
            matched = true;
            tree.select(&view, found);
        }
        if matched {
            self.selected_save(cx);
            self.auto_mark_selected();
        } else if !self.saves.searched.is_empty() {
            self.set_status(format!("Pattern not found: {}", self.saves.searched), true);
        }
    }
}
