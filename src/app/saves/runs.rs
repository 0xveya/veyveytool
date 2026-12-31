//! Runs in the Saves tab: their splits with the saves for each, and editing
//! them.
use super::{
    about::{field_name, field_value, pair_of},
    drag::{Dragged, What},
    view::counted,
    *,
};
use gpui::component::{input::TextareaState, menu::ContextMenuExt as _};
use veyveytool_runs::Run;
use veyveytool_saves::{RunOrder, meta::Edit};

/// The splits of a run as text, one per line.
pub(super) struct SplitsEditor {
    run: String,
    pub(super) state: Entity<TextareaState>,
    _subscription: Subscription,
}

/// What's chosen in the list of the open run's splits.
#[derive(Default)]
pub(super) struct RunList {
    /// The split new saves are for.
    pub(super) split: Option<String>,
    pub(super) row: Option<RunRow>,
    /// A save whose row is selected once there is one.
    pub(super) follow: Option<EntryId>,
    /// The splits are shown as text.
    pub(super) editing: bool,
    pub(super) editor: Option<SplitsEditor>,
}

/// A row of the open run.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum RunRow {
    /// A split by its key, or saves for no split in particular if it's empty.
    Split(String),
    /// A save under the split, what it was put there on, and its stored pair
    /// (preserving deleted split keys so dragging removes the real pairing).
    Save {
        split: String,
        save: EntryId,
        holder: EntryId,
        pair: veyveytool_saves::meta::Pair,
    },
}

/// The splits of a run in order, each with its saves after it, in one pass.
fn rows(run: &Run, view: &View) -> Vec<RunRow> {
    let mut by_split: HashMap<&str, Vec<&veyveytool_saves::Paired>> = HashMap::new();
    let mut orphan: Vec<&veyveytool_saves::Paired> = Vec::new();
    for paired in &view.paired {
        if paired.pair.run != run.key {
            continue;
        }
        if run.split(&paired.pair.split).is_some() {
            by_split
                .entry(paired.pair.split.as_str())
                .or_default()
                .push(paired);
        } else {
            orphan.push(paired);
        }
    }
    let mut rows = Vec::with_capacity(run.splits.len() + orphan.len() + 1);
    for split in &run.splits {
        rows.push(RunRow::Split(split.key.clone()));
        if let Some(paired) = by_split.remove(split.key.as_str()) {
            rows.extend(paired.into_iter().map(|paired| RunRow::Save {
                split: split.key.clone(),
                save: paired.save,
                holder: paired.holder,
                pair: paired.pair.clone(),
            }));
        }
    }
    if !orphan.is_empty() {
        rows.push(RunRow::Split(String::new()));
        rows.extend(orphan.into_iter().map(|paired| RunRow::Save {
            split: String::new(),
            save: paired.save,
            holder: paired.holder,
            pair: paired.pair.clone(),
        }));
    }
    rows
}

/// Which of the `rows` a command goes to from the one `at` it, around the ends
/// unless it has a count. `None` if it isn't about moving.
fn moved(command: Command, count: Option<usize>, at: Option<usize>, rows: usize) -> Option<usize> {
    let last = rows.saturating_sub(1);
    Some(match (command, count) {
        (Command::OnDown, Some(count)) => at.map_or(count - 1, |at| at + count).min(last),
        (Command::OnUp, Some(count)) => at.unwrap_or(last + 1).saturating_sub(count),
        (Command::SelectFirst | Command::SelectLast, Some(count)) => (count - 1).min(last),
        (Command::OnDown, None) => at.map_or(0, |at| if at == last { 0 } else { at + 1 }),
        (Command::OnUp, None) => at.map_or(last, |at| at.checked_sub(1).unwrap_or(last)),
        (Command::SelectFirst, None) => 0,
        (Command::SelectLast, None) => last,
        _ => return None,
    })
}

/// What a save has to say to be for this split.
pub(super) fn pair_for(run: &Run, split: &str) -> veyveytool_saves::meta::Pair {
    pair_of(run, run.split(split))
}

impl Desktop {
    /// Put a split before the one in this place, or at the end.
    pub(super) fn move_split(&mut self, key: &str, to: usize, cx: &mut Context<Self>) {
        let Some(run) = self.saves.run.clone() else {
            return;
        };
        let Some(splits) = self.saves.runs.get_mut(&run).map(|run| &mut run.splits) else {
            return;
        };
        let Some(from) = splits.iter().position(|split| split.key == key) else {
            return;
        };
        let split = splits.remove(from);
        let to = if to > from { to - 1 } else { to };
        splits.insert(to.min(splits.len()), split);
        self.run_changed(&run, cx);
    }

    /// The runs of the library's game.
    pub(super) fn game_runs(&self) -> impl Iterator<Item = &Run> {
        let game = self.saves_game().map_or("", game_id);
        // A game that isn't known has the runs of any game.
        self.saves.runs.of(game)
    }

    pub(super) fn run_rows(&self) -> Vec<RunRow> {
        (self.open_run())
            .map(|run| rows(run, &self.saves.view))
            .unwrap_or_default()
    }

    pub(super) fn show_run(&mut self, run: Option<String>, cx: &mut Context<Self>) {
        self.finish_splits(cx);
        self.saves.run = run;
        self.saves.run_list.split = None;
        self.saves.run_list.row = None;
        self.save_now(saver::SaveTarget::Session, cx);
        // Splits first, saves for them after.
        if self.open_run().is_some_and(|run| run.splits.is_empty()) {
            self.saves.run_list.editing = true;
        }
    }

    /// The game that runs are made for now.
    fn new_runs_game(&self) -> Option<Game> {
        if self.saves.for_hits {
            (GAMES.into_iter()).find(|game| game_id(*game) == self.hits_game())
        } else {
            self.saves_game()
        }
    }

    pub(super) fn add_runs(&mut self, runs: Vec<Run>, cx: &mut Context<Self>) {
        let game = self.new_runs_game().map_or("", game_id);
        let (all, mut first) = (runs.len(), None);
        let mut here = 0;
        for mut run in runs {
            // Of many runs, each belongs to the game it's named after.
            let named = (all > 1)
                .then(|| veyveytool_saves::games::in_title(&run.name)?.game)
                .flatten();
            // Shared runs say it themselves.
            if run.games().is_empty() {
                run.game = named.unwrap_or(game).to_owned();
            }
            if all == 1 || run.is_in(game) {
                here += 1;
                first.get_or_insert_with(|| run.key.clone());
            }
            self.saves.runs.entries.push(run);
        }
        self.save_now(saver::SaveTarget::Runs, cx);
        if here < all {
            let runs = counted(all, "run", "runs");
            self.set_status(format!("Imported {runs}, {here} of this game"), false);
        }
        match first {
            Some(first) if self.saves.for_hits => self.count_run(&first, cx),
            Some(first) => self.show_run(Some(first), cx),
            None => {}
        }
    }

    pub(in crate::app) fn import_splits(&mut self, cx: &mut Context<Self>) {
        self.choose_path(PathFor::Splits, cx);
    }

    /// Ask for the page of a design for the overlay.
    pub(in crate::app) fn ask_for_page(&mut self, cx: &mut Context<Self>) {
        self.saves.for_hits = true;
        self.choose_path(PathFor::Page, cx);
    }

    pub(in crate::app) fn splits_chosen(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        // The files of hit counters have more than splits.
        if self.saves.for_hits
            && let Ok(found) = veyveytool_hits::import::read(path)
        {
            self.offer_counter(found, cx);
            return;
        }
        match veyveytool_runs::import(path) {
            Ok(runs) if runs.len() == 1 => {
                let done = format!("Imported {}", runs[0].name);
                self.add_runs(runs, cx);
                self.set_status(done, false);
            }
            // The file of a hit counter has every game's.
            Ok(mut runs) => {
                let game = self.new_runs_game().map(game_id);
                runs.sort_by_key(|run| {
                    let named = veyveytool_saves::games::in_title(&run.name);
                    named.and_then(|known| known.game) != game || game.is_none()
                });
                let item = |title: String, detail: String, runs: Vec<Run>| PickItem {
                    title,
                    detail,
                    action: Action::Saves(SavesAction::AddRuns(runs.into())),
                    game: None,
                };
                let mut items: Vec<_> = (runs.iter())
                    .map(|run| {
                        let splits = counted(run.splits.len(), "split", "splits");
                        item(run.name.clone(), splits, vec![run.clone()])
                    })
                    .collect();
                items.push(item(
                    "Every run".into(),
                    counted(runs.len(), "run", "runs"),
                    runs,
                ));
                let desktop = cx.entity();
                let window = self.ui.main_window;
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, window, cx| {
                        desktop.update(cx, |this, cx| {
                            this.open_picker(items, "Run to import…", window, cx);
                        });
                    });
                });
            }
            Err(error) => self.set_status(format!("Import splits: {error:#}"), true),
        }
    }

    pub(super) fn rename_run(&mut self, key: &str, name: String, cx: &mut Context<Self>) {
        if let Some(run) = self.saves.runs.get_mut(key) {
            run.name = name;
        }
        self.run_changed(key, cx);
    }

    pub(super) fn delete_run(&mut self, key: &str, cx: &mut Context<Self>) {
        // What saves say about it goes too.
        let gone: Vec<_> = (self.saves.view.paired.iter())
            .filter(|paired| paired.pair.run == key)
            .map(|paired| (paired.holder, paired.pair.clone()))
            .collect();
        for (holder, pair) in gone {
            self.edit_entries(&[holder], &[Edit::Pair(pair, false)]);
        }
        self.saves.runs.entries.retain(|run| run.key != key);
        self.forget_icon(&icons::run(key), cx);
        self.save_now(saver::SaveTarget::Runs, cx);
        self.forget_run(key, cx);
        if self.saves.run.as_deref() == Some(key) {
            self.saves.run_list.editing = false;
            self.saves.run_list.editor = None;
            self.show_run(None, cx);
        }
    }

    /// Save a run, and tell the saves that are for it about new names.
    fn run_changed(&mut self, key: &str, cx: &mut Context<Self>) {
        self.save_now(saver::SaveTarget::Runs, cx);
        let Some(run) = self.saves.runs.get(key) else {
            return;
        };
        let mut renamed: Vec<_> = (self.saves.view.paired.iter())
            .filter(|paired| paired.pair.run == key)
            .filter_map(|paired| {
                let split = run.split(&paired.pair.split);
                let mut pair = pair_of(run, split);
                if split.is_none() {
                    // A deleted split keeps its last name.
                    pair.split.clone_from(&paired.pair.split);
                    pair.split_name.clone_from(&paired.pair.split_name);
                }
                (pair != paired.pair).then_some((paired.holder, pair))
            })
            .collect();
        renamed.dedup();
        for (holder, pair) in renamed {
            self.edit_entries(&[holder], &[Edit::Pair(pair, true)]);
        }
    }

    /// Take what's in the editor of the splits.
    pub(in crate::app) fn finish_splits(&mut self, cx: &mut Context<Self>) {
        self.take_splits(cx);
        self.saves.run_list.editor = None;
        self.saves.run_list.editing = false;
        self.hits.editing = false;
    }

    fn take_splits(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.saves.run_list.editor else {
            return;
        };
        let (key, text) = (editor.run.clone(), editor.state.read(cx).value());
        let Some(run) = self.saves.runs.get_mut(&key) else {
            return;
        };
        let before = run.clone();
        run.edit(&text);
        if *run != before {
            self.hits.board.edited(&before, run);
            self.save_now(saver::SaveTarget::Tallies, cx);
            self.run_changed(&key, cx);
        }
    }

    /// The order to go through the splits in, of the open run or else of the
    /// one the active save is for.
    pub(super) fn run_order(&self) -> Option<RunOrder> {
        let run = self.open_run().or_else(|| {
            let pair = self.saves.view.active_run()?;
            self.saves.runs.get(&pair.run)
        })?;
        Some(veyveytool_core::saves::order(run))
    }

    /// Select a row of the run, and its save in the tree.
    pub(super) fn select_run_row(&mut self, row: RunRow, cx: &mut Context<Self>) {
        // Only a split itself says where the next import goes. A save may be
        // loaded to play on from, and the game knows how far that is.
        self.saves.run_list.split = match &row {
            RunRow::Split(split) if !split.is_empty() => Some(split.clone()),
            _ => None,
        };
        self.saves.run_list.follow = None;
        if let RunRow::Save { save, .. } = &row {
            let view = self.saves.view.clone();
            if view.position(*save).is_some() {
                let changed = self.saves.tree.selected != Some(*save);
                self.saves.tree.select(&view, *save);
                self.selected_save(cx);
                if changed {
                    self.auto_mark_selected();
                }
            } else {
                // It's in another profile.
                self.saves.send(veyveytool_saves::Request::Reveal(*save));
            }
        }
        self.saves.run_list.row = Some(row);
        cx.notify();
    }

    /// Select the row of a save that was just imported or loaded, which may
    /// only be paired a moment later.
    pub(super) fn follow_save(&mut self) {
        let Some(entry) = self.saves.run_list.follow else {
            return;
        };
        let is_it = |row: &RunRow| matches!(row, RunRow::Save { save, .. } if *save == entry);
        let rows = self.run_rows();
        if let Some(at) = rows.iter().position(is_it) {
            self.saves.run_list.row = rows.get(at).cloned();
            self.saves.run_list.follow = None;
            if let Some(scroll) = self.ui.lists.get("saves-run") {
                scroll.scroll_to_item(at, ScrollStrategy::Nearest);
            }
        }
    }

    /// The keys that make sense on the list of splits; `true` if it was one.
    pub(super) fn run_command(
        &mut self,
        command: Command,
        count: Option<usize>,
        cx: &mut Context<Self>,
    ) -> bool {
        let rows = self.run_rows();
        let at = (self.saves.run_list.row.as_ref())
            .and_then(|row| rows.iter().position(|own| own == row));
        let Some(to) = moved(command, count, at, rows.len()) else {
            return match command {
                // They're about the tree, or about a save when a split is selected.
                Command::OnLeft
                | Command::OnRight
                | Command::JumpToParent
                | Command::DownDirectory
                | Command::UpDirectory
                | Command::OpenAllFolds
                | Command::CloseAllFolds
                | Command::MarkEntry
                | Command::Reset
                | Command::MoveEntries
                | Command::MoveEntriesTopLevel
                | Command::MoveUp
                | Command::MoveDown
                | Command::EnterSearch
                | Command::RepeatLastSearch
                | Command::RepeatLastSearchBackward
                | Command::CreateFolder
                | Command::CreateFolderTopLevel => true,
                Command::LoadSaveFile
                | Command::MarkSaveFile
                | Command::ReplaceSaveFile
                | Command::Rename
                | Command::DeleteFile => {
                    !matches!(self.saves.run_list.row, Some(RunRow::Save { .. }))
                }
                _ => false,
            };
        };
        if let Some(row) = rows.get(to) {
            self.select_run_row(row.clone(), cx);
            if let Some(scroll) = self.ui.lists.get("saves-run") {
                scroll.scroll_to_item(to, ScrollStrategy::Nearest);
            }
        }
        true
    }

    /// The list of splits, or their editor.
    pub(super) fn run_view(
        &mut self,
        view: &Arc<View>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.saves.run_list.editing {
            let done = Action::Saves(SavesAction::EditSplits(false));
            return match self.open_run().cloned() {
                Some(run) => self.splits_editor(&run, done, window, cx),
                None => column().flex_1().into_any_element(),
            };
        }
        let rows: Rc<[RunRow]> = self.run_rows().into();
        if rows.is_empty() {
            return column()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_3()
                .child(muted("No splits"))
                .child(self.button(
                    "saves-edit-splits",
                    "Edit splits",
                    Action::Saves(SavesAction::EditSplits(true)),
                    true,
                    cx,
                ))
                .into_any_element();
        }
        let scroll = self.ui.lists.entry("saves-run".into()).or_default().clone();
        let view = view.clone();
        let list = uniform_list(
            "saves-run",
            rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| this.run_row(&view, &rows, index, cx))
                    .collect()
            }),
        )
        .track_scroll(&scroll)
        .h_full();
        div()
            .id("saves-run-drop")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .py_1()
            .on_drag_move(cx.listener(Self::drag_moved))
            .on_drop(cx.listener(|this, dragged: &Dragged, _, cx| this.dropped(dragged, cx)))
            .child(list)
            .children(self.drop_line())
            .vertical_scrollbar(&scroll)
            .into_any_element()
    }

    fn run_row(
        &self,
        view: &Arc<View>,
        rows: &Rc<[RunRow]>,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let accent = ACCENT.get();
        let own = rows[index].clone();
        let selected = self.saves.run_list.row.as_ref() == Some(&own);
        let line = row()
            .id(("run-row", index))
            .w_full()
            .h(dp(view::ROW))
            .px_4()
            .gap_2()
            .cursor_pointer()
            .map(|row| {
                let used = match &own {
                    RunRow::Save { save, .. } => self.saves.used_color(*save, accent),
                    RunRow::Split(_) => None,
                };
                if self.is_drop_row(index) {
                    row.bg(landing(accent))
                } else if let Some(color) = used {
                    row.bg(color)
                } else if selected {
                    row.bg(self.selection())
                } else {
                    row.hover(|style| style.bg(HOVER.rgb()))
                }
            });
        let dragged;
        let line = match &own {
            RunRow::Split(key) => {
                let run = self.open_run();
                let number = run.and_then(|run| run.splits.iter().position(|s| s.key == *key));
                let name = number.and_then(|at| Some(run?.splits[at].name.clone()));
                dragged = name.clone().map(|name| Dragged {
                    what: What::Split(key.clone()),
                    icon: None,
                    label: name.into(),
                    grab: px(0.),
                });
                let has_save = matches!(rows.get(index + 1), Some(RunRow::Save { .. }));
                line.child(
                    muted(number.map_or(String::new(), |at| (at + 1).to_string()))
                        .w(dp(24.))
                        .flex_shrink_0()
                        .text_size(dp(12.)),
                )
                .child(
                    label(name.unwrap_or_else(|| "No split".into()))
                        .truncate()
                        .when(!has_save, |this| this.text_color(MUTED.rgb())),
                )
            }
            RunRow::Save {
                split: _,
                save,
                holder,
                pair,
            } => {
                let active = view.active_save == Some(*save);
                let other = view.position(*save).is_none();
                let (path, profile) = view
                    .finder_entry(*save)
                    .map(|(path, profile)| (path.to_owned(), profile.to_owned()))
                    .unwrap_or_default();
                let weapon = (view.node(*save).and_then(|node| node.meta.as_deref()))
                    .and_then(|meta| meta.field("weapon"))
                    .map(ToOwned::to_owned);
                // One that's here because of its folder stays with that.
                dragged = (save == holder).then(|| Dragged {
                    what: What::Paired(*save, pair.clone()),
                    icon: Some("saves"),
                    label: path.clone().into(),
                    grab: px(0.),
                });
                line.pl(dp(48.))
                    .child(self.entry_icon(*save, false, active))
                    .child(label(path).truncate().when(active, |this| {
                        this.text_color(rgb(accent)).font_weight(FontWeight::MEDIUM)
                    }))
                    .child(div().flex_1())
                    .children(if other { Some(profile) } else { weapon }.map(|text| {
                        muted(text)
                            .text_size(dp(12.))
                            .max_w(relative(0.45))
                            .truncate()
                    }))
            }
        };
        let split = match &own {
            RunRow::Split(key) if !key.is_empty() => {
                self.open_run().map(|run| (run.key.clone(), key.clone()))
            }
            _ => None,
        };
        let desktop = cx.entity();
        let line = line
            .when_some(dragged, |line, dragged| {
                line.on_drag(dragged, |dragged: &Dragged, grab, _, cx| {
                    dragged.carried(grab, cx)
                })
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                window.focus(&this.ui.focus, cx);
                this.select_run_row(own.clone(), cx);
                if event.click_count() == 2
                    && let RunRow::Save { save, .. } = &own
                {
                    this.saves_action(SavesAction::Load(*save), window, cx);
                }
            }));
        match split {
            Some((run, split)) => (line.context_menu(move |menu, _, cx| {
                Self::split_menu(&desktop, &run, &split, menu, cx)
            }))
            .into_any_element(),
            None => line.into_any_element(),
        }
    }

    /// The splits of a run as text.
    pub(in crate::app) fn splits_editor(
        &mut self,
        run: &Run,
        done: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if (self.saves.run_list.editor.as_ref()).is_none_or(|editor| editor.run != run.key) {
            let state = cx.new(|cx| {
                let mut state = TextareaState::new(window, cx)
                    .placeholder("One split per line, # before an area");
                state.set_value(run.text(), window, cx);
                state.focus(window, cx);
                state
            });
            let subscription =
                cx.subscribe_in(&state, window, |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Blur) {
                        this.take_splits(cx);
                    }
                });
            self.saves.run_list.editor = Some(SplitsEditor {
                run: run.key.clone(),
                state,
                _subscription: subscription,
            });
        }
        let editor = self
            .saves
            .run_list
            .editor
            .as_ref()
            .expect("it was just made");
        column()
            .flex_1()
            .min_h_0()
            .gap_3()
            .p_4()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(gpui::component::input::Textarea::new(&editor.state).h_full()),
            )
            .child(
                row()
                    .child(div().flex_1())
                    .child(self.button("splits-done", "Done", done, true, cx).primary()),
            )
            .into_any_element()
    }

    /// What the details show while a split and none of its saves is selected.
    pub(super) fn split_details(&self, cx: &Context<Self>) -> Option<Div> {
        let RunRow::Split(key) = self.saves.run_list.row.as_ref()? else {
            return None;
        };
        let run = self.open_run()?;
        let name = run.split(key).map_or("No split", |split| &split.name);
        let saves = self.run_rows();
        let saves = (saves.iter())
            .filter(|row| matches!(row, RunRow::Save { split, .. } if split == key))
            .count();
        let view = &self.saves.view;
        Some(
            column()
                .gap_5()
                .p_4()
                .child(
                    column()
                        .gap_1()
                        .child(widgets::card_title(name.to_owned()).truncate())
                        .child(muted(view::counted(saves, "save", "saves")).text_size(dp(12.))),
                )
                .child(row().gap_2().child(self.button(
                    "split-add",
                    "Add a save",
                    Action::Saves(SavesAction::PickForSplit),
                    !view.finder.is_empty(),
                    cx,
                ))),
        )
    }

    /// The saves of the open game, as rows that pair one with a split.
    pub(in crate::app) fn saves_for(&self, run: &str, split: &str) -> Vec<PickItem> {
        let Some(run) = self.saves.runs.get(run) else {
            return Vec::new();
        };
        let pair = pair_of(run, run.split(split));
        (self.save_items(true).into_iter())
            .map(|mut item| {
                if let Action::Saves(SavesAction::Reveal(entry)) = item.action {
                    let edits = [Edit::Pair(pair.clone(), true)];
                    item.action =
                        Action::Saves(SavesAction::Edit(Rc::new([entry]), Rc::new(edits)));
                }
                item
            })
            .collect()
    }

    /// Choose a save for the selected split.
    pub(super) fn pick_for_split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = self.open_run() else {
            return;
        };
        let split = self.saves.run_list.split.as_deref().unwrap_or_default();
        let items = self.saves_for(&run.key, split);
        self.open_picker(items, "Find a save…", window, cx);
    }
}

/// The text of a row in the tree: what a save is for, in its fewest words.
pub(in crate::app) fn summary(meta: &veyveytool_saves::meta::Meta) -> Option<String> {
    let split = (meta.runs.iter())
        .map(|pair| &pair.split_name)
        .find(|name| !name.is_empty())
        .cloned();
    let place = || {
        let link = meta.links.iter().find(|link| link.kind == "place");
        link.map(|link| link.name.clone())
            .or_else(|| meta.snapshot.as_ref()?.place.clone())
    };
    let boss = || meta.field("boss").map(ToOwned::to_owned);
    let first = || {
        // Every save of some games has a level, which says little in a list.
        let is_told = |key| {
            meta.snapshot
                .as_ref()
                .is_some_and(|taken| taken.facts.contains_key(key))
        };
        let mut fields = meta.fields().into_iter();
        let field = fields.find(|field| field.is_set || is_told(field.key))?;
        Some(format!(
            "{} {}",
            field_name(field.key),
            field_value(field.key, field.value)
        ))
    };
    split.or_else(boss).or_else(place).or_else(first)
}

#[cfg(test)]
mod tests {
    use super::{Command, Run, RunRow, View, fixture::Library, moved, rows, summary};
    use veyveytool_saves::Paired;

    #[test]
    fn every_split_is_listed_with_its_saves() {
        let mut library = Library::new();
        let [a, b] = ["a", "b"].map(|name| library.save(None, name));
        let run = Run::new("Any%", ["Asylum".to_owned(), "Taurus".to_owned()]);
        let asylum = run.splits[0].key.clone();
        let paired = |save, split: &str| Paired {
            save,
            holder: save,
            pair: veyveytool_saves::meta::Pair {
                run: run.key.clone(),
                split: split.into(),
                ..Default::default()
            },
        };
        let mut view = View::default();
        view.paired = vec![paired(a, &asylum), paired(b, "deleted")];
        let row = |split: &str, stored: &str, save| RunRow::Save {
            split: split.into(),
            save,
            holder: save,
            pair: veyveytool_saves::meta::Pair {
                run: run.key.clone(),
                split: stored.into(),
                ..Default::default()
            },
        };
        let split = |key: &str| RunRow::Split(key.into());
        assert_eq!(
            rows(&run, &view),
            [
                split(&asylum),
                row(&asylum, &asylum, a),
                split(&run.splits[1].key),
                split(""),
                row("", "deleted", b),
            ]
        );
        assert_eq!(rows(&run, &View::default()).len(), 2);
    }

    #[test]
    fn keys_go_around_the_rows_and_counts_stop_at_the_ends() {
        let go = |command, count, at| moved(command, count, at, 4);
        assert_eq!(go(Command::OnDown, None, Some(3)), Some(0));
        assert_eq!(go(Command::OnUp, None, Some(0)), Some(3));
        assert_eq!(go(Command::OnDown, Some(9), Some(1)), Some(3));
        assert_eq!(go(Command::OnUp, Some(9), Some(1)), Some(0));
        // From outside the list, the first row down and the last up.
        assert_eq!(go(Command::OnDown, None, None), Some(0));
        assert_eq!(go(Command::OnUp, None, None), Some(3));
        assert_eq!(go(Command::OnDown, Some(2), None), Some(1));
        assert_eq!(go(Command::OnUp, Some(1), None), Some(3));
        assert_eq!(go(Command::SelectLast, Some(2), None), Some(1));
        assert_eq!(go(Command::SelectLast, None, Some(0)), Some(3));
        assert_eq!(go(Command::Rename, None, Some(0)), None);
        assert_eq!(moved(Command::OnDown, Some(5), None, 0), Some(0));
    }

    #[test]
    fn a_row_says_the_most_telling_thing() {
        use veyveytool_saves::meta::{Link, Meta, Pair, Snapshot};
        let mut meta = Meta::default();
        assert_eq!(summary(&meta), None);
        let taken = Snapshot {
            place: Some("Firelink Shrine".into()),
            facts: [("ng".to_owned(), "1".to_owned())].into(),
            ..Default::default()
        };
        meta.snapshot = Some(taken.clone());
        assert_eq!(summary(&meta).as_deref(), Some("Firelink Shrine"));
        meta.links = vec![Link {
            kind: "place".into(),
            game: String::new(),
            id: String::new(),
            name: "Anor Londo".into(),
        }];
        assert_eq!(summary(&meta).as_deref(), Some("Anor Londo"));
        // A run without a split says nothing about where it is.
        meta.runs = vec![Pair::default()];
        assert_eq!(summary(&meta).as_deref(), Some("Anor Londo"));
        meta.runs[0].split_name = "Taurus".into();
        assert_eq!(summary(&meta).as_deref(), Some("Taurus"));
        let mut only_facts = Meta::default();
        only_facts.snapshot = Some(Snapshot {
            place: None,
            ..taken
        });
        assert_eq!(summary(&only_facts).as_deref(), Some("NG+ NG+"));
    }
}
