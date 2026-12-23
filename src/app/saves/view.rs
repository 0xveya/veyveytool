use super::*;
use super::{
    about::{field_name, field_value},
    drag::{Dragged, What},
    import::offer_row,
    runs::{RunRow, summary},
};
use gpui::component::ElementExt as _;
use gpui::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use veyveytool_saves::{
    filter,
    meta::{Field as Detail, FieldEdit, Meta, TAG_KEY},
};
use widgets::{card, card_title, kbd, page_header, page_title};

pub(super) const ROW: f32 = 30.;
const INDENT: f32 = 18.;
const DETAILS: f32 = 330.;
/// A list with more than this is searched, not shown in a menu.
const LONG: usize = 12;

/// How far in a row or a line at this depth starts.
pub(super) fn indent(depth: usize) -> f32 {
    12. + depth as f32 * INDENT
}

/// The depth whose rows start here.
pub(super) fn depth_at(x: f32) -> f32 {
    ((x - 12.) / INDENT).max(0.)
}

fn run(command: Command) -> Action {
    Action::Saves(SavesAction::Run(command))
}

pub(super) fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

pub(super) fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.0} KB", bytes as f64 / 1024.),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.),
    }
}

/// A name as the tree shows it.
fn shown_name(node: &veyveytool_saves::Node, config: &Config) -> String {
    if config.hide_extensions
        && !node.is_folder
        && let Some((stem, _)) = node.name.rsplit_once('.')
        && !stem.is_empty()
    {
        return stem.to_owned();
    }
    node.name.clone()
}

fn link_glyph(link: &Link) -> &'static str {
    match &*link.kind {
        "place" => "map",
        "item" | "loadout" => "items",
        "graces" => "travel",
        _ => "dashboard",
    }
}

impl Desktop {
    pub(in crate::app) fn saves_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.start_saves(cx);
        let view = self.saves.view.clone();
        let room = self.saves.room.clone();
        let desktop = cx.entity().downgrade();
        let page = column()
            .id("saves-page")
            .flex_1()
            .min_h_0()
            .h_full()
            .relative()
            // How it's laid out depends on how big the pane is.
            .on_prepaint(move |bounds, _, cx| {
                if room.replace(bounds.size) != bounds.size {
                    let desktop = desktop.clone();
                    cx.defer(move |cx| {
                        let _ = desktop.update(cx, |_, cx| cx.notify());
                    });
                }
            })
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| {
                if this.saves.count.take().is_some() {
                    cx.notify();
                }
            }));
        if view.needs_upgrade {
            return page
                .when(self.open_custom.is_none(), |page| {
                    page.child(page_header().child(page_title("Saves")))
                })
                .child(self.upgrade_view(cx))
                .into_any_element();
        }
        let header = self.saves_header(&view, window, cx);
        let page = page.child(header);
        if !self.saves.ready {
            return page.into_any_element();
        }
        if view.game.is_none() {
            return page
                .child(self.found_view(cx))
                .children(self.prompt_bar(window, cx))
                .children(self.saves_keys_view(cx))
                .into_any_element();
        }
        let room = self.saves.room.get();
        // The details go under the list where there's no room beside it.
        let below = room.width <= px(DETAILS * 2.);
        let details = (!below || room.height >= px(DETAILS * 1.5))
            .then(|| self.save_details(&view, window, cx))
            .flatten();
        let tree = if self.open_run().is_some() {
            self.run_view(&view, window, cx)
        } else {
            self.saves_tree(&view, cx)
        };
        let marked_strip = self.open_run().is_none() && !self.saves.tree.marked.is_empty();
        let tree_area = div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(tree)
            .children(self.saves.count.get().map(|count| {
                div()
                    .absolute()
                    .right_3()
                    .bottom(px(if marked_strip { 36. } else { 8. }))
                    .px_1()
                    .rounded_md()
                    .bg(rgb(SURFACE))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .child(kbd(count.to_string()))
            }));
        page.child(
            div()
                .flex()
                .when(below, |page| page.flex_col())
                .flex_1()
                .min_h_0()
                .child(
                    column()
                        .flex_1()
                        .min_h_0()
                        .when(!below, |list| list.h_full())
                        .children(self.saves_problems(&view, cx))
                        .children(self.offers_bar(cx))
                        .child(tree_area)
                        .children(self.prompt_bar(window, cx)),
                )
                .children(details),
        )
        .children(self.saves_keys_view(cx))
        .into_any_element()
    }

    /// The selected row, plainer while the keys are for another pane.
    pub(super) fn selection(&self) -> gpui::Rgba {
        if self.open_custom.is_none() || self.saves.has_keys {
            rgba((self.appearance.accent() << 8) | 0x26)
        } else {
            rgb(HOVER)
        }
    }

    fn saves_header(
        &mut self,
        view: &Arc<View>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let config = self.saves.config.clone();
        let in_workspace = self.open_custom.is_some();
        let narrow = self.saves.room.get().width < px(760.);
        let mut header = if in_workspace {
            row()
                .flex_shrink_0()
                .min_h(px(36.))
                .px_3()
                .py_1()
                .gap_2()
                .border_b_1()
                .border_color(rgb(BORDER))
                .when(narrow, |header| header.flex_wrap())
        } else {
            page_header().when(narrow, |header| {
                header.h_auto().min_h(px(52.)).py_2().flex_wrap()
            })
        };
        if !in_workspace && (!narrow || view.game.is_none()) {
            header = header.child(page_title("Saves"));
        }
        if view.game.is_some() {
            header = header.children(List::ALL.map(|list| self.list_menu(list, view, cx)));
            header = if self.open_run().is_some() {
                header.children(self.run_buttons(narrow, cx))
            } else if view.nodes.is_empty() {
                header
            } else {
                header.child(self.filter_input(narrow, window, cx))
            };
        }
        header = header.child(div().flex_1());
        if let Some((done, total)) = self.saves.progress {
            header = header
                .child(muted(format!("Importing {done} of {total}")))
                .child(self.icon_button(
                    "saves-import-stop",
                    "close",
                    "Stop importing · What's copied stays",
                    Action::Saves(SavesAction::Import(ImportAction::Stop)),
                    true,
                    cx,
                ));
        }
        if view.game.is_none() {
            return header.into_any_element();
        }
        let can_lock = view.known.is_none_or(|known| known.read_only);
        if let Some(read_only) = view.read_only.filter(|on| *on || can_lock) {
            header = header.child(
                self.icon_button(
                    "saves-read-only",
                    if read_only { "lock" } else { "lock-open" },
                    if read_only {
                        "The game can't change its save · Click to allow it"
                    } else {
                        "Make the game's save read-only"
                    },
                    Action::Saves(SavesAction::ReadOnly(!read_only)),
                    true,
                    cx,
                )
                .selected(read_only),
            );
        }
        header
            .child(self.icon_button(
                "saves-keys",
                "keyboard",
                config.hint("Keys", Command::ToggleHelp),
                run(Command::ToggleHelp),
                true,
                cx,
            ))
            .child(self.more_menu(view, cx))
            .child(
                self.button(
                    "saves-import",
                    "Import",
                    run(Command::ImportSaveFile),
                    view.save_file.is_some() && view.profile.is_some(),
                    cx,
                )
                .primary()
                .tooltip(config.hint("Copy the game's save here", Command::ImportSaveFile)),
            )
            .into_any_element()
    }

    /// The button in the header that opens a list: a menu, or a search once
    /// the list is long.
    fn list_menu(&self, list: List, view: &View, cx: &Context<Self>) -> AnyElement {
        let config = &self.saves.config;
        let (id, what, name, key, is_long) = match list {
            List::Games => (
                "saves-game",
                "Game",
                view.game_row().map_or("Game", |game| &game.name),
                config.keys(Command::OpenGameWindow).next().cloned(),
                view.games.len() > LONG,
            ),
            List::Profiles => (
                "saves-profile",
                "Profile",
                (view.profile_row()).map_or("No profile", |profile| &profile.name),
                config.keys(Command::OpenProfileWindow).next().cloned(),
                view.profiles.len() > LONG,
            ),
            List::Runs => (
                "saves-run-menu",
                "Run",
                self.open_run().map_or("All saves", |run| &run.name),
                config.extra_key(Extra::Runs),
                // +1 for "All saves"; avoid scanning paired saves on every frame when long.
                self.game_runs().take(LONG).count() >= LONG,
            ),
        };
        let tooltip = key.map_or(what.to_owned(), |key| format!("{what} · {key}"));
        let button = Button::new(id)
            .label(name.to_owned())
            .accessibility_label(format!("{what}: {name}"))
            .tooltip(tooltip)
            .dropdown_caret(true);
        if is_long {
            return button
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.saves_action(SavesAction::Search(list), window, cx);
                }))
                .into_any_element();
        }
        let row = |name: &str, action, open| (name.to_owned(), action, open);
        let rows: Vec<_> = match list {
            List::Games => view
                .games
                .iter()
                .map(|game| {
                    let open = Some(game.id) == view.game;
                    row(&game.name, SavesAction::Game(game.id), open)
                })
                .collect(),
            List::Profiles => view
                .profiles
                .iter()
                .map(|profile| {
                    let open = Some(profile.id) == view.profile;
                    row(&profile.name, SavesAction::Profile(profile.id), open)
                })
                .collect(),
            List::Runs => {
                let open = self.open_run().map(|run| run.key.as_str());
                let all = row("All saves", SavesAction::ShowRun(None), open.is_none());
                let runs = self.listed_runs().into_iter().map(|(run, _)| {
                    let action = SavesAction::ShowRun(Some(run.key.clone()));
                    row(&run.name, action, open == Some(&run.key))
                });
                std::iter::once(all).chain(runs).collect()
            }
        };
        let desktop = cx.entity();
        let extras = self.list_actions(list);
        button
            .dropdown_menu_with_anchor(Anchor::TopLeft, move |mut menu, _, _| {
                let item = |text: &str, action: &SavesAction| {
                    Self::menu_action(&desktop, text.to_owned(), Action::Saves(action.clone()))
                };
                for (name, action, open) in &rows {
                    menu = menu.item(item(name, action).checked(*open));
                }
                menu = menu.separator();
                for (name, action) in &extras {
                    menu = menu.item(item(name, action));
                }
                menu
            })
            .into_any_element()
    }

    /// What can be done with a list besides opening something in it.
    pub(super) fn list_actions(&self, list: List) -> Vec<(String, SavesAction)> {
        let view = &self.saves.view;
        let mut actions = Vec::new();
        match list {
            List::Games => {
                for (known, file) in &self.saves.installed {
                    let has = |game: &veyveytool_saves::GameRow| {
                        veyveytool_saves::games::identify(&game.name, None)
                            .is_some_and(|other| other.name == known.name)
                    };
                    if !view.games.iter().any(has) {
                        actions.push((
                            format!("Add {}", known.name),
                            SavesAction::AddGame(known.folder_name(), file.clone()),
                        ));
                    }
                }
                actions.push(("Add another game…".into(), SavesAction::ChooseFile(None)));
                if let Some(row) = view.game_row() {
                    let name = &row.name;
                    actions.extend([
                        (
                            format!("Change save file of {name}…"),
                            SavesAction::ChooseFile(Some(row.id)),
                        ),
                        (format!("Rename {name}…"), SavesAction::RenameGame(row.id)),
                        (format!("Delete {name}…"), SavesAction::DeleteGame(row.id)),
                    ]);
                }
            }
            List::Profiles => {
                actions.push(("New profile…".into(), SavesAction::NewProfile));
                if let Some(row) = view.profile_row() {
                    let name = &row.name;
                    actions.extend([
                        (
                            format!("Rename {name}…"),
                            SavesAction::RenameProfile(row.id),
                        ),
                        (
                            format!("Delete {name}…"),
                            SavesAction::DeleteProfile(row.id),
                        ),
                    ]);
                }
            }
            List::Runs => {
                actions.push(("New run…".into(), SavesAction::NewRun));
                actions.push(("Import splits…".into(), SavesAction::ImportSplits));
                if let Some(run) = self.open_run() {
                    let (name, key) = (&run.name, &run.key);
                    actions.extend([
                        (
                            format!("Rename {name}…"),
                            SavesAction::RenameRun(key.clone()),
                        ),
                        (
                            format!("Delete {name}…"),
                            SavesAction::DeleteRun(key.clone()),
                        ),
                    ]);
                }
            }
        }
        actions
    }

    /// The runs of the game with how many saves this profile has for each, the
    /// ones it has any for first. Computed in a single pass over paired saves.
    pub(super) fn listed_runs(&self) -> Vec<(&veyveytool_runs::Run, usize)> {
        let mut counts: HashMap<&str, std::collections::HashSet<EntryId>> = HashMap::new();
        for paired in &self.saves.view.paired {
            counts
                .entry(paired.pair.run.as_str())
                .or_default()
                .insert(paired.save);
        }
        let mut runs: Vec<_> = (self.game_runs())
            .map(|run| {
                let saves = counts.get(run.key.as_str()).map_or(0, |set| set.len());
                (run, saves)
            })
            .collect();
        runs.sort_by_key(|(_, saves)| *saves == 0);
        runs
    }

    fn run_buttons(&self, narrow: bool, cx: &Context<Self>) -> Vec<Button> {
        let load_btn = |id: &'static str, label_text: &'static str, glyph, tooltip, action| {
            if narrow {
                self.icon_button(id, glyph, tooltip, Action::Saves(action), true, cx)
            } else {
                self.button(id, label_text, Action::Saves(action), true, cx)
                    .ghost()
                    .small()
                    .icon(icon(glyph).size(px(14.)))
                    .tooltip(tooltip)
            }
        };
        vec![
            load_btn(
                "saves-previous-split",
                "Load prev",
                "undo",
                "Overwrite the game's save with the previous split's save",
                SavesAction::LoadSplit(-1),
            ),
            load_btn(
                "saves-next-split",
                "Load next",
                "skip-next",
                "Overwrite the game's save with the next split's save",
                SavesAction::LoadSplit(1),
            ),
            self.icon_button(
                "saves-edit-run",
                "edit",
                "Edit the splits",
                Action::Saves(SavesAction::EditSplits(!self.saves.edit_splits)),
                true,
                cx,
            )
            .selected(self.saves.edit_splits),
        ]
    }

    fn filter_input(
        &mut self,
        narrow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let filter = self.saves.filter.clone();
        let is_filtered = self.saves.tree.is_filtered();
        let has_text = !filter.is_empty();
        let matches = self.saves.tree.matches;
        let hint = (self.saves.config.extra_key(Extra::Filter))
            .map_or(String::new(), |key| format!(" · {key}"));
        let input = self.input(
            self.context(),
            Field::SavesFilter,
            filter,
            "Filter",
            window,
            cx,
        );
        let filter_key = self.field_key(self.context(), Field::SavesFilter, window);
        let focused = self
            .inputs
            .get(&filter_key)
            .is_some_and(|entry| entry.state.read(cx).focus_handle(cx).is_focused(window));
        let show_input = !narrow || is_filtered || has_text || focused;
        let tip = "Like  #hitless  boss:sif  -weapon:club  ng:0  level:<40  run:any%  \
                   killed:quelaag  has:note";
        row()
            .gap_1()
            .when(show_input, |line| {
                line.w(px(270.)).min_w(px(120.)).flex_shrink(1.)
            })
            .child(
                div()
                    .id("saves-filter")
                    .flex_1()
                    .min_w_0()
                    .when(!show_input, |input| input.hidden())
                    .tooltip(move |window, cx| {
                        gpui::component::tooltip::Tooltip::new(tip).build(window, cx)
                    })
                    .child(input.small().when(is_filtered, |input| {
                        input.suffix(muted(matches.to_string()).text_size(px(12.)))
                    })),
            )
            .child(if is_filtered || has_text {
                self.icon_button(
                    "saves-filter-clear",
                    "close",
                    "Clear the filter",
                    Action::Saves(SavesAction::ClearFilter),
                    true,
                    cx,
                )
            } else {
                self.icon_button(
                    "saves-filter-pick",
                    "search",
                    format!("Filter by a tag, boss, weapon…{hint}"),
                    Action::Saves(SavesAction::PickFilter),
                    true,
                    cx,
                )
            })
            .into_any_element()
    }

    fn more_menu(&self, view: &Arc<View>, cx: &Context<Self>) -> AnyElement {
        let desktop = cx.entity();
        let has_saves = view.save_count() > 0;
        let can_undo = view.can_undo_load;
        let sources: Vec<_> = self
            .saves
            .sources
            .all()
            .iter()
            .filter(|source| source.is_ready())
            .map(|source| {
                let organizer = source.organizer.trim_end_matches(" Save Organizer");
                let text = format!("Import {} ({organizer})", source.game);
                (text, Rc::from([source.id.clone()]))
            })
            .collect();
        let idle = self.saves.progress.is_none();
        Button::new("saves-more")
            .ghost()
            .icon(icon("more"))
            .tooltip("More")
            .accessibility_label("More")
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                let item = |text: &str, action| {
                    Self::menu_action(&desktop, text.to_owned(), Action::Saves(action))
                };
                menu = menu.item(item("New folder…", SavesAction::Run(Command::CreateFolder)));
                if has_saves {
                    menu = menu
                        .item(item(
                            "Load a random save",
                            SavesAction::Run(Command::LoadRandomSaveFile),
                        ))
                        .item(item(
                            "Find in every profile…",
                            SavesAction::Run(Command::OpenFuzzyFinderGlobal),
                        ));
                }
                if can_undo {
                    menu = menu.item(item("Undo the last load", SavesAction::UndoLoad));
                }
                menu = menu.separator();
                for (text, id) in &sources {
                    let start = ImportAction::Start(Rc::clone(id));
                    menu = menu.item(item(text, SavesAction::Import(start)).disabled(!idle));
                }
                menu.item(
                    item(
                        "Import from a folder…",
                        SavesAction::Import(ImportAction::Folder),
                    )
                    .disabled(!idle),
                )
                .separator()
                .item(item("Show in file manager", SavesAction::ShowFile))
            })
            .into_any_element()
    }

    /// State files bawa can't read, which keep changes from being saved.
    fn saves_problems(&self, view: &View, cx: &Context<Self>) -> Option<AnyElement> {
        if view.problems.is_empty() {
            return None;
        }
        let danger = Theme::global(cx).danger;
        let rows = view.problems.iter().enumerate().map(|(index, problem)| {
            let text = SharedString::from(problem.clone());
            label(text.clone())
                .id(("saves-problem", index))
                .truncate()
                .text_size(px(12.))
                .text_color(danger)
                .tooltip(move |window, cx| {
                    gpui::component::tooltip::Tooltip::new(text.clone()).build(window, cx)
                })
        });
        Some(
            column()
                .gap_1()
                .px_4()
                .py_2()
                .children(rows)
                .into_any_element(),
        )
    }

    fn upgrade_view(&self, cx: &Context<Self>) -> AnyElement {
        column()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_4()
            .child(icon("saves").size(px(28.)).text_color(rgb(MUTED)))
            .child(label("These saves are in bawa 0.1's format"))
            .child(
                self.button(
                    "saves-upgrade",
                    "Upgrade",
                    Action::Saves(SavesAction::Upgrade),
                    true,
                    cx,
                )
                .primary()
                .tooltip(
                    "Keeps every save and their order. bawa 0.1 can't open them afterwards, \
                     newer versions can. Its old files stay in .bawa-0.1-backup.",
                ),
            )
            .into_any_element()
    }

    /// Games and organizers found on this computer, while there's no game yet.
    fn found_view(&self, cx: &Context<Self>) -> AnyElement {
        let mut list = column().w(px(560.)).max_w_full().gap_6();
        if self.has_offers() {
            list = list.child(self.offers(cx));
        }
        let games: Vec<_> = (self.saves.installed.iter())
            .filter(|(known, _)| !self.offers_game(known))
            .collect();
        if !games.is_empty() {
            let rows = games.iter().enumerate().map(|(i, (known, file))| {
                offer_row(
                    format!("saves-installed-{i}"),
                    known.name,
                    muted(veyveytool_saves::paths::short(file)),
                    self.button(
                        format!("saves-add-{i}"),
                        "Add",
                        Action::Saves(SavesAction::AddGame(known.folder_name(), file.clone())),
                        true,
                        cx,
                    ),
                )
            });
            list = list.child(
                column()
                    .child(card_title("Games").pb_1())
                    .children(rows.collect::<Vec<_>>()),
            );
        }
        if !self.has_offers() && self.saves.installed.is_empty() {
            list = list.child(muted("No games found"));
        }
        list = list.child(
            row()
                .gap_2()
                .child(self.button(
                    "saves-choose-file",
                    "Choose a save file…",
                    Action::Saves(SavesAction::ChooseFile(None)),
                    true,
                    cx,
                ))
                .child(self.button(
                    "saves-import-folder",
                    "Import from a folder…",
                    Action::Saves(SavesAction::Import(ImportAction::Folder)),
                    self.saves.progress.is_none(),
                    cx,
                )),
        );
        div()
            .id("saves-found")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(column().items_center().p_6().child(list))
            .into_any_element()
    }

    fn saves_tree(&mut self, view: &Arc<View>, cx: &mut Context<Self>) -> AnyElement {
        if view.nodes.is_empty() {
            return column()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_3()
                .child(muted(if view.profile.is_none() {
                    "No profiles"
                } else {
                    "No saves"
                }))
                .when(view.profile.is_none(), |this| {
                    this.child(self.button(
                        "saves-new-profile",
                        "New profile",
                        Action::Saves(SavesAction::NewProfile),
                        true,
                        cx,
                    ))
                })
                .into_any_element();
        }
        if self.saves.tree.rows.is_empty() {
            return column()
                .flex_1()
                .items_center()
                .justify_center()
                .child(muted("No saves match"))
                .into_any_element();
        }
        let scroll = self.lists.entry("saves".into()).or_default().clone();
        let nodes = view.clone();
        let list = uniform_list(
            "saves-tree",
            self.saves.tree.rows.len(),
            cx.processor(
                move |this,
                      range: std::ops::Range<usize>,
                      _: &mut Window,
                      cx: &mut Context<Self>| {
                    // Worked out once, as every marked row drags all of them.
                    let marked: Rc<[EntryId]> = this.saves.tree.marked(&nodes).into();
                    range
                        .filter_map(|row| {
                            let index = *this.saves.tree.rows.get(row)?;
                            Some(this.save_row(&nodes, (row, index), &marked, cx))
                        })
                        .collect()
                },
            ),
        )
        .track_scroll(&scroll)
        .h_full();
        let marked_count = self.saves.tree.marked.len();
        let list_wrap = div()
            .id("saves-drop")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .py_1()
            .on_drag_move(cx.listener(Self::drag_moved))
            .on_drop(cx.listener(|this, dragged: &Dragged, _, cx| this.dropped(dragged, cx)))
            .child(list)
            .children(self.drop_line())
            .vertical_scrollbar(&scroll);
        if marked_count == 0 {
            return list_wrap.into_any_element();
        }
        column()
            .flex_1()
            .min_h_0()
            .child(list_wrap)
            .child(
                row()
                    .flex_shrink_0()
                    .h(px(28.))
                    .px_4()
                    .gap_2()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(SURFACE))
                    .child(
                        muted(format!("{marked_count} marked"))
                            .text_size(px(12.))
                            .flex_1(),
                    )
                    .child(
                        self.button(
                            "saves-clear-marks",
                            "Clear",
                            run(Command::Reset),
                            true,
                            cx,
                        )
                        .ghost()
                        .xsmall(),
                    ),
            )
            .into_any_element()
    }

    fn save_row(
        &self,
        view: &Arc<View>,
        (at, index): (usize, usize),
        all_marked: &Rc<[EntryId]>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let accent = self.appearance.accent();
        let node = &view.nodes[index];
        let id = node.id;
        let tree = &self.saves.tree;
        let selected = tree.selected == Some(id);
        let marked = tree.marked.contains(&id);
        let active = view.active_save == Some(id);
        let is_folder = node.is_folder;
        let open = is_folder && tree.is_open(id);
        // What the open question is about.
        let to_delete =
            matches!(&self.saves.prompt, Some(Prompt::Delete(all)) if all.contains(&id));
        let name = shown_name(node, &self.saves.config);
        let dragged = Dragged {
            what: What::Entries(if marked {
                all_marked.clone()
            } else {
                Rc::new([id])
            }),
            label: if marked && tree.marked.len() > 1 {
                counted(tree.marked.len(), "entry", "entries").into()
            } else {
                name.clone().into()
            },
            accent,
        };
        let meta = node.meta.as_deref();
        let show_summary = self.saves.room.get().width >= px(340.);
        let summary = show_summary.then(|| meta.and_then(summary)).flatten();
        let has_note = meta.is_some_and(|meta| !meta.note.is_empty());
        let desktop = cx.entity();
        let menu_config = self.saves.config.clone();
        let guides = (0..node.depth).map(|level| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(indent(level) + 7.))
                .w(px(1.))
                .bg(rgb(DIVIDER))
        });
        row()
            .id(SharedString::from(format!("save-{id:?}")))
            .relative()
            .w_full()
            .h(px(ROW))
            .pl(px(indent(node.depth)))
            .pr_4()
            .gap_2()
            .cursor_pointer()
            .children(guides)
            .map(|row| {
                if self.is_drop_row(at) {
                    row.bg(rgba((accent << 8) | 0x50))
                } else if to_delete {
                    row.bg(Theme::global(cx).danger.opacity(0.3))
                } else if let Some(color) = self.saves.used_color(id, accent) {
                    row.bg(color)
                } else if selected {
                    row.bg(self.selection())
                } else if marked {
                    row.bg(rgba((accent << 8) | 0x12))
                        .hover(|style| style.bg(rgb(HOVER)))
                } else {
                    row.hover(|style| style.bg(rgb(HOVER)))
                }
            })
            .child(
                div()
                    .id(SharedString::from(format!("save-fold-{id:?}")))
                    .size(px(16.))
                    .flex_shrink_0()
                    .when(is_folder, |this| {
                        this.child(
                            icon(if open { "expand" } else { "chevron" })
                                .size(px(16.))
                                .text_color(rgb(MUTED)),
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                let view = this.saves.view.clone();
                                this.saves.tree.toggle(&view, id);
                                window.focus(&this.focus, cx);
                                cx.stop_propagation();
                                cx.notify();
                            },
                        ))
                    }),
            )
            .child(
                icon(if is_folder { "folder" } else { "saves" })
                    .size(px(16.))
                    .flex_shrink_0()
                    .text_color(rgb(if active { accent } else { MUTED })),
            )
            .when(marked, |this| {
                this.child(
                    icon("check")
                        .size(px(13.))
                        .flex_shrink_0()
                        .text_color(rgb(accent)),
                )
            })
            .child(label(name).truncate().flex_shrink_1().when(active, |this| {
                this.text_color(rgb(accent)).font_weight(FontWeight::MEDIUM)
            }))
            .when(active, |this| {
                this.child(
                    div()
                        .size(px(6.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(rgb(accent)),
                )
            })
            .child(div().flex_1())
            .when(has_note, |this| {
                this.child(icon("events").size(px(13.)).text_color(rgb(MUTED)))
            })
            .children(summary.map(|summary| {
                muted(summary)
                    .text_size(px(12.))
                    .max_w(relative(0.45))
                    .truncate()
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    let view = this.saves.view.clone();
                    this.saves.tree.select(&view, id);
                    this.selected_save(cx);
                    window.focus(&this.focus, cx);
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                let view = this.saves.view.clone();
                window.focus(&this.focus, cx);
                if event.modifiers().secondary(cx) && !this.saves.tree.marked.remove(&id) {
                    this.saves.tree.marked.insert(id);
                }
                let changed = this.saves.tree.selected != Some(id);
                this.saves.tree.select(&view, id);
                this.selected_save(cx);
                if changed {
                    this.auto_mark_selected();
                }
                if event.click_count() == 2 {
                    if is_folder {
                        this.saves.tree.toggle(&view, id);
                    } else {
                        this.saves_action(SavesAction::Load(id), window, cx);
                    }
                }
                cx.notify();
            }))
            .on_drag(dragged, |dragged: &Dragged, _, _, cx| {
                let dragged = dragged.clone();
                cx.new(|_| dragged)
            })
            .context_menu(move |menu, _, _| entry_menu(menu, &desktop, &menu_config, id, is_folder))
            .into_any_element()
    }

    fn save_details(
        &mut self,
        view: &Arc<View>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.open_run().is_some() {
            match &self.saves.row {
                Some(RunRow::Save { save, .. }) if self.saves.tree.selected == Some(*save) => {}
                Some(RunRow::Split(_)) => {
                    let body = self.split_details(cx)?;
                    return Some(self.details_pane(body));
                }
                _ => return None,
            }
        }
        let node = self.saves.tree.node(view)?;
        let (id, is_folder) = (node.id, node.is_folder);
        let config = self.saves.config.clone();
        let mut body = column().gap_3().p_4();

        let mut title = column()
            .gap_1()
            .child(card_title(shown_name(node, &config)).truncate());
        let state =
            if is_folder {
                let index = view.position(id)?;
                let inside = &view.nodes[index + 1..node.end];
                Some(counted(
                    inside.iter().filter(|node| !node.is_folder).count(),
                    "save",
                    "saves",
                ))
            } else {
                let active = (view.active_save == Some(id)).then_some("Active".to_owned());
                let info = self.saves.info.filter(|(entry, ..)| *entry == id).map(
                    |(_, bytes, modified)| {
                        let modified = modified
                            .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
                            .map(|time| veyveytool_core::events::date(time.as_millis() as i64));
                        [Some(size(bytes)), modified]
                            .into_iter()
                            .flatten()
                            .collect::<Vec<_>>()
                            .join(" · ")
                    },
                );
                let state: Vec<_> = [active, info].into_iter().flatten().collect();
                (!state.is_empty()).then(|| state.join(" · "))
            };
        title = title.children(state.map(|text| muted(text).text_size(px(12.))));
        body = body.child(title);

        let mut actions = row().gap_2();
        if !is_folder {
            actions = actions
                .child(
                    self.button(
                        "save-load",
                        "Load",
                        Action::Saves(SavesAction::Load(id)),
                        view.save_file.is_some(),
                        cx,
                    )
                    .primary()
                    .tooltip(config.hint("Copy over the game's save", Command::LoadSaveFile)),
                )
                .child(
                    self.button(
                        "save-replace",
                        "Replace…",
                        run(Command::ReplaceSaveFile),
                        view.save_file.is_some(),
                        cx,
                    )
                    .tooltip(config.hint("Replace with the game's save", Command::ReplaceSaveFile)),
                );
        }
        actions = actions
            .child(div().flex_1())
            .child(self.icon_button(
                "save-rename",
                "edit",
                config.hint("Rename", Command::Rename),
                run(Command::Rename),
                true,
                cx,
            ))
            .child(self.icon_button(
                "save-delete",
                "delete",
                config.hint("Delete", Command::DeleteFile),
                run(Command::DeleteFile),
                true,
                cx,
            ));
        body = body.child(actions);

        let meta = node.meta.clone();
        let about = meta.clone().unwrap_or_default();
        let has_fields = !about.fields().is_empty();
        let has_tags = !about.tags.is_empty();
        let has_runs = !about.runs.is_empty();
        let has_links = meta.as_ref().is_some_and(|meta| !meta.links.is_empty());
        let attached = self.snapshot.connection.is_some()
            && self.snapshot.game.is_some()
            && self.snapshot.game == self.saves_game();
        if has_fields {
            body = body.child(self.save_fields(id, is_folder, &about, cx));
        }
        if has_tags {
            body = body.child(self.save_tags(id, &about, cx));
        }
        if has_runs {
            body = body.child(self.save_runs(id, &about, cx));
        }
        if has_links {
            let mut bound = column()
                .gap_1()
                .child(
                    row()
                        .child(card_title("Links").flex_1())
                        .child(self.icon_button(
                            "save-link",
                            "add",
                            "Link a place, item or workspace",
                            Action::Saves(SavesAction::PickLink),
                            true,
                            cx,
                        )),
                );
            for (index, link) in meta.iter().flat_map(|meta| &meta.links).enumerate() {
                bound = bound.child(
                    row()
                        .group("save-link")
                        .gap_1()
                        .child(
                            self.button(
                                format!("save-link-{index}"),
                                "",
                                Action::Saves(SavesAction::OpenLink(link.clone())),
                                true,
                                cx,
                            )
                            .ghost()
                            .small()
                            .flex_1()
                            .min_w_0()
                            .accessibility_label(link.name.clone())
                            .child(
                                row()
                                    .w_full()
                                    .gap_2()
                                    .child(icon(link_glyph(link)).size(px(15.)).text_color(rgb(MUTED)))
                                    .child(label(link.name.clone()).truncate()),
                            ),
                        )
                        .child(
                            self.icon_button(
                                format!("save-unlink-{index}"),
                                "close",
                                format!("Unlink {}", link.name),
                                Action::Saves(SavesAction::Edit(
                                    Rc::new([id]),
                                    Rc::new([Edit::Link(link.clone(), false)]),
                                )),
                                true,
                                cx,
                            )
                            .xsmall(),
                        ),
                );
            }
            body = body.child(bound);
        }
        let mut missing: Vec<(&'static str, SavesAction)> = Vec::new();
        if !has_fields {
            missing.push(("Detail…", SavesAction::About(Extra::Field)));
        }
        if !has_tags {
            missing.push(("Tag…", SavesAction::About(Extra::Tag)));
        }
        if !has_runs {
            missing.push(("Run split…", SavesAction::About(Extra::Run)));
        }
        if !has_links {
            missing.push(("Link…", SavesAction::PickLink));
        }
        if !missing.is_empty() || (!has_fields && !is_folder && attached) {
            let desktop = cx.entity();
            let mut add_row = row().gap_2();
            if !missing.is_empty() {
                add_row = add_row.child(
                    Button::new("save-add-meta")
                        .label("Add")
                        .icon(icon("add").size(px(14.)))
                        .ghost()
                        .small()
                        .dropdown_caret(true)
                        .dropdown_menu_with_anchor(Anchor::TopLeft, move |mut menu, _, _| {
                            for (text, action) in &missing {
                                menu = menu.item(Self::menu_action(
                                    &desktop,
                                    (*text).to_owned(),
                                    Action::Saves(action.clone()),
                                ));
                            }
                            menu
                        }),
                );
            }
            if !has_fields && !is_folder && attached {
                add_row = add_row.child(self.icon_button(
                    "save-reread-empty",
                    "refresh",
                    "Read details from the game",
                    Action::Saves(SavesAction::Reread(id)),
                    true,
                    cx,
                ));
            }
            body = body.child(add_row);
        }
        body = body.child(
            self.save_note(
                id,
                meta.as_ref()
                    .map(|meta| meta.note.clone())
                    .unwrap_or_default(),
                window,
                cx,
            ),
        );
        if let Some(taken) = meta.as_ref().and_then(|meta| meta.snapshot.as_ref()) {
            body = body.child(character(taken));
        }
        if let Some(meta) = meta.filter(|meta| !meta.other.is_empty()) {
            let rows = meta.other.iter().map(|(key, value)| fact(key, value));
            body = body.child(
                column()
                    .gap_1()
                    .child(card_title("Other apps"))
                    .children(rows.collect::<Vec<_>>()),
            );
        }
        Some(self.details_pane(body))
    }

    fn details_pane(&mut self, body: Div) -> AnyElement {
        let scroll = self
            .scrolls
            .entry("save-details".into())
            .or_default()
            .clone();
        let pane = if self.saves.room.get().width <= px(DETAILS * 2.) {
            div().w_full().h(relative(0.45)).border_t_1()
        } else {
            div().w(px(DETAILS)).h_full().border_l_1()
        };
        pane.relative()
            .flex_shrink_0()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .id("save-details")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(body),
            )
            .vertical_scrollbar(&scroll)
            .into_any_element()
    }

    /// The title of a part of the details, with a button to add to it.
    fn about_title(&self, title: &'static str, extra: Extra, cx: &Context<Self>) -> Div {
        let mut hint = extra.label().to_owned();
        if let Some(key) = self.saves.config.extra_key(extra) {
            hint += &format!(" · {key}");
        }
        let edited = self.edited().len();
        row()
            .gap_2()
            .child(card_title(title).flex_1())
            .children((edited > 1).then(|| muted(format!("{edited} marked")).text_size(px(12.))))
            .child(self.icon_button(
                format!("save-add-{title}"),
                "add",
                hint,
                Action::Saves(SavesAction::About(extra)),
                true,
                cx,
            ))
    }

    fn save_fields(&self, id: EntryId, is_folder: bool, meta: &Meta, cx: &Context<Self>) -> Div {
        let mut title = self.about_title("Details", Extra::Field, cx);
        let attached = self.snapshot.connection.is_some()
            && self.snapshot.game.is_some()
            && self.snapshot.game == self.saves_game();
        if !is_folder && attached {
            title = title.child(self.icon_button(
                "save-reread",
                "refresh",
                "Read them from the game again",
                Action::Saves(SavesAction::Reread(id)),
                true,
                cx,
            ));
        }
        let rows = meta
            .fields()
            .into_iter()
            .map(|field| self.save_field(id, &field, cx));
        column()
            .gap_1()
            .child(title)
            .children(rows.collect::<Vec<_>>())
    }

    fn save_field(&self, id: EntryId, field: &Detail, cx: &Context<Self>) -> Div {
        let (key, name) = (field.key, field_name(field.key));
        let value = field_value(key, field.value);
        let reset = field.is_set.then(|| {
            let tooltip = match field.detected {
                Some(detected) => format!("Detected: {}", field_value(key, detected)),
                None => format!("Remove {name}"),
            };
            let edit = Edit::Field(key.to_owned(), FieldEdit::Reset);
            self.icon_button(
                format!("save-field-reset-{key}"),
                if field.detected.is_some() {
                    "refresh"
                } else {
                    "close"
                },
                tooltip,
                Action::Saves(SavesAction::Edit(Rc::new([id]), Rc::new([edit]))),
                true,
                cx,
            )
            .xsmall()
        });
        row()
            .gap_2()
            .h(px(26.))
            .text_size(px(13.))
            .child(muted(name.clone()).w(px(76.)).flex_shrink_0().truncate())
            .child(
                self.button(
                    format!("save-field-{key}"),
                    "",
                    Action::Saves(SavesAction::PickValue(key.to_owned())),
                    true,
                    cx,
                )
                .ghost()
                .small()
                .flex_1()
                .min_w_0()
                .accessibility_label(format!("{name}: {value}"))
                .child(row().w_full().child(label(value).truncate())),
            )
            .children(reset)
    }

    fn save_tags(&self, id: EntryId, meta: &Meta, cx: &Context<Self>) -> Div {
        let tags = meta.tags.iter().map(|tag| {
            let part = filter::part(TAG_KEY, tag);
            let edit = Edit::Tag(tag.clone(), false);
            row()
                .child(
                    self.button(
                        format!("save-tag-{tag}"),
                        format!("#{tag}"),
                        Action::Saves(SavesAction::AddFilter(part)),
                        true,
                        cx,
                    )
                    .ghost()
                    .small()
                    .tooltip("Filter by it"),
                )
                .child(
                    self.icon_button(
                        format!("save-untag-{tag}"),
                        "close",
                        format!("Remove #{tag}"),
                        Action::Saves(SavesAction::Edit(Rc::new([id]), Rc::new([edit]))),
                        true,
                        cx,
                    )
                    .xsmall(),
                )
        });
        let tags: Vec<_> = tags.collect();
        column()
            .gap_1()
            .child(self.about_title("Tags", Extra::Tag, cx))
            .when(!tags.is_empty(), |this| {
                this.child(div().flex().flex_wrap().gap_x_2().children(tags))
            })
    }

    fn save_runs(&self, id: EntryId, meta: &Meta, cx: &Context<Self>) -> Div {
        let rows = meta.runs.iter().enumerate().map(|(index, pair)| {
            let edit = Edit::Pair(pair.clone(), false);
            let exists = self.saves.runs.get(&pair.run).is_some();
            row()
                .gap_1()
                .child(
                    self.button(
                        format!("save-run-{index}"),
                        "",
                        Action::Saves(SavesAction::ShowRun(Some(pair.run.clone()))),
                        exists,
                        cx,
                    )
                    .ghost()
                    .small()
                    .flex_1()
                    .min_w_0()
                    .accessibility_label(pair.label())
                    .child(row().w_full().child(label(pair.label()).truncate())),
                )
                .child(
                    self.icon_button(
                        format!("save-unpair-{index}"),
                        "close",
                        format!("Remove from {}", pair.label()),
                        Action::Saves(SavesAction::Edit(Rc::new([id]), Rc::new([edit]))),
                        true,
                        cx,
                    )
                    .xsmall(),
                )
        });
        column()
            .gap_1()
            .child(self.about_title("Runs", Extra::Run, cx))
            .children(rows.collect::<Vec<_>>())
    }

    fn save_note(
        &mut self,
        entry: EntryId,
        stored: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let editions = self.saves_editions();
        if self
            .saves
            .note
            .as_ref()
            .is_none_or(|note| note.entry != entry)
        {
            self.saves.send_note();
            let state = cx.new(|cx| {
                let mut state = TextareaState::new(window, cx).placeholder("Note");
                state.set_value(stored.clone(), window, cx);
                state
            });
            let subscription = cx.subscribe_in(
                &state,
                window,
                |this, state, event: &InputEvent, _, cx| match event {
                    InputEvent::Change => {
                        let text = state.read(cx).value().to_string();
                        if let Some(note) = &mut this.saves.note {
                            note.unsent = Some(text);
                        }
                        this.saves.note_edits += 1;
                        let edit = this.saves.note_edits;
                        cx.spawn(async move |this, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(500))
                                .await;
                            let _ = this.update(cx, |this, _| {
                                if this.saves.note_edits == edit {
                                    this.saves.send_note();
                                }
                            });
                        })
                        .detach();
                        let editions = this.saves_editions();
                        this.refresh_note_tokens(state, &editions, cx);
                    }
                    InputEvent::Blur => this.saves.send_note(),
                    _ => {}
                },
            );
            self.refresh_note_tokens(&state, &editions, cx);
            self.saves.note = Some(NoteEditor {
                entry,
                state,
                stored: stored.clone(),
                unsent: None,
                _subscription: subscription,
            });
        }
        let note = self.saves.note.as_mut().expect("it was just made");
        let state = note.state.clone();
        // Changed in another app; what's being typed here wins.
        if note.stored != stored
            && note.unsent.is_none()
            && !state.read(cx).focus_handle(cx).is_focused(window)
        {
            note.stored = stored.clone();
            if state.read(cx).value().as_ref() != stored {
                state.update(cx, |state, cx| state.set_value(stored, window, cx));
                self.refresh_note_tokens(&state, &editions, cx);
            }
        }
        column()
            .gap_1()
            .child(
                row()
                    .child(card_title("Notes").flex_1())
                    .child(
                        self.button(
                            "save-note-link",
                            "[[link]]",
                            Action::Saves(SavesAction::PickNoteLink),
                            true,
                            cx,
                        )
                        .ghost()
                        .xsmall()
                        .tooltip("Insert a [[link]] to a place or item"),
                    ),
            )
            .child(self.note_editor(&state, cx).h(px(130.)))
            .into_any_element()
    }

    /// The bar at the bottom that asks for a name or a confirmation.
    fn prompt_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let prompt = self.saves.prompt.clone()?;
        let view = self.saves.view.clone();
        let name_of = |id: EntryId| {
            view.node(id)
                .map(|node| node.name.clone())
                .unwrap_or_default()
        };
        let (question, answer) = match &prompt {
            Prompt::Rename(_) | Prompt::RenameGame(_) | Prompt::RenameProfile(_) => {
                ("Rename".to_owned(), "Rename")
            }
            Prompt::NewFolder(_) => ("New folder".to_owned(), "Create"),
            Prompt::NewProfile(_) => ("New profile".to_owned(), "Create"),
            Prompt::RenameRun(_) => ("Rename".to_owned(), "Rename"),
            Prompt::NewRun => ("New run".to_owned(), "Create"),
            Prompt::NewGame(_) => ("Name of the game".to_owned(), "Add"),
            Prompt::Search { .. } => ("Search".to_owned(), "Find"),
            Prompt::Path(wanted) if wanted.is_folder() => {
                ("Path of the folder".to_owned(), wanted.answer())
            }
            Prompt::Path(wanted) => ("Path of the file".to_owned(), wanted.answer()),
            Prompt::Replace(save) => (
                format!("Replace {} with the game's current save?", name_of(*save)),
                "Replace",
            ),
            Prompt::Delete(entries) => (
                match entries.as_slice() {
                    [entry] => {
                        let inside = view
                            .position(*entry)
                            .map_or(0, |index| view.nodes[index].end - index - 1);
                        let with = if inside > 0 {
                            format!(" and {} in it", counted(inside, "entry", "entries"))
                        } else {
                            String::new()
                        };
                        format!("Delete {}{with}?", name_of(*entry))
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
                },
                "Delete",
            ),
            Prompt::DeleteGame(game) => (
                format!(
                    "Delete {} with all its profiles and saves?",
                    (view.games.iter())
                        .find(|row| row.id == *game)
                        .map_or("the game", |row| &row.name)
                ),
                "Delete",
            ),
            Prompt::DeleteRun(key) => (
                format!(
                    "Delete {}? Its saves stay.",
                    (self.saves.runs.get(key)).map_or("the run", |run| &run.name)
                ),
                "Delete",
            ),
            Prompt::DeleteProfile(profile) => (
                format!(
                    "Delete {} with its {}?",
                    (view.profiles.iter())
                        .find(|row| row.id == *profile)
                        .map_or("the profile", |row| &row.name),
                    counted(view.saves_in(*profile), "save", "saves")
                ),
                "Delete",
            ),
        };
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
            .min_h(px(ROW_HEIGHT))
            .px_4()
            .py_2()
            .gap_3()
            .border_t_1()
            .border_color(rgb(BORDER))
            .bg(rgb(SURFACE))
            .child(if is_text {
                muted(question).flex_shrink_0()
            } else {
                label(question).flex_1().min_w(px(140.))
            });
        if is_text {
            let text = self.saves.text.clone();
            let input = self.input(self.context(), Field::Saves, text, "", window, cx);
            let danger = Theme::global(cx).danger;
            bar = bar.child(div().flex_1().min_w(px(120.)).child(
                input.small().when(search_miss, |input| {
                    input.suffix(
                        label("0 matches")
                            .text_size(px(12.))
                            .text_color(danger),
                    )
                }),
            ));
        }
        let deletes = matches!(
            prompt,
            Prompt::Delete(_)
                | Prompt::DeleteGame(_)
                | Prompt::DeleteProfile(_)
                | Prompt::DeleteRun(_)
        );
        let confirm = self
            .button(
                "saves-confirm",
                answer,
                Action::Saves(SavesAction::Confirm),
                true,
                cx,
            )
            .small();
        Some(
            bar.child(if deletes {
                confirm.danger()
            } else {
                confirm.primary()
            })
            .child(
                self.button(
                    "saves-cancel",
                    "Cancel",
                    Action::Saves(SavesAction::Cancel),
                    true,
                    cx,
                )
                .small()
                .ghost(),
            )
            .into_any_element(),
        )
    }

    /// Every command with the keys bawa's config binds to it.
    fn saves_keys_view(&mut self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.saves.help {
            return None;
        }
        let scroll = self.scrolls.entry("saves-keys".into()).or_default().clone();
        let config = &self.saves.config;
        let commands = (Command::ALL.iter())
            .filter(|command| **command != Command::Quit)
            .map(|command| {
                let keys: Vec<_> = config.keys(*command).map(ToString::to_string).collect();
                (command.label(), keys)
            });
        let counted = [
            ("5 rows down", Command::OnDown),
            ("Row 5", Command::SelectLast),
        ]
        .into_iter()
        .map(|(name, command)| {
            let key = config.keys(command).next();
            (
                name,
                key.map(|key| format!("5 {key}")).into_iter().collect(),
            )
        });
        let extras = Extra::ALL.into_iter().map(|extra| {
            let key = config.extra_key(extra).map(|chord| chord.to_string());
            (extra.label(), key.into_iter().collect())
        });
        let rows: Vec<_> = (commands.chain(extras).chain(counted))
            .filter(|(_, keys)| !keys.is_empty())
            .map(|(name, keys)| {
                row()
                    .h(px(26.))
                    .gap_1()
                    .child(label(name).text_size(px(13.)).flex_1().truncate())
                    .children(keys.into_iter().map(kbd))
            })
            .collect();
        let narrow = self.saves.room.get().width < px(640.);
        let half = if narrow {
            rows.len()
        } else {
            rows.len().div_ceil(2)
        };
        let mut rows = rows.into_iter();
        let left: Vec<_> = rows.by_ref().take(half).collect();
        Some(
            div()
                .id("saves-keys-back")
                .absolute()
                .inset_0()
                .bg(rgba(0x000000aa))
                .flex()
                .justify_center()
                .items_start()
                .when(!narrow, |back| back.pt(px(60.)))
                .occlude()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.saves.help = false;
                    cx.notify();
                }))
                .child(
                    card()
                        .id("saves-keys-card")
                        .relative()
                        .w(px(if narrow { 380. } else { 700. }))
                        .max_w_full()
                        .max_h(relative(0.9))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .id("saves-keys-list")
                                .max_h(relative(1.))
                                .overflow_y_scroll()
                                .track_scroll(&scroll)
                                .child(
                                    div()
                                        .flex()
                                        .gap_8()
                                        .child(column().flex_1().children(left))
                                        .when(!narrow, |list| {
                                            list.child(column().flex_1().children(rows))
                                        }),
                                ),
                        )
                        .vertical_scrollbar(&scroll),
                )
                .into_any_element(),
        )
    }
}

fn fact(name: &str, value: &str) -> Div {
    row()
        .gap_3()
        .text_size(px(13.))
        .child(muted(name.to_owned()).flex_shrink_0())
        .child(div().flex_1())
        .child(label(value.to_owned()).truncate())
}

/// Who the save was made with, and where.
fn character(taken: &Taken) -> Div {
    let mut stats = div().flex().flex_wrap().gap_x_4();
    for (name, value) in &taken.stats {
        stats = stats.child(fact(name, value).w(px(136.)));
    }
    let mut body = column().gap_1().child(card_title("Character"));
    if let Some(place) = &taken.place {
        body = body.child(fact("Near", place));
    }
    if let Some(killed) = &taken.killed {
        let names = SharedString::from(killed.join(", "));
        body = body.child(
            fact("Bosses killed", &killed.len().to_string())
                .id("save-killed")
                .when(!killed.is_empty(), |this| {
                    this.tooltip(move |window, cx| {
                        gpui::component::tooltip::Tooltip::new(names.clone()).build(window, cx)
                    })
                }),
        );
    }
    body.child(fact(
        "Saved",
        &veyveytool_core::events::date(taken.at_ms as i64),
    ))
    .child(stats)
}

fn entry_menu(
    menu: PopupMenu,
    desktop: &Entity<Desktop>,
    config: &Config,
    id: EntryId,
    is_folder: bool,
) -> PopupMenu {
    let item = |text: &str, action: SavesAction| -> PopupMenuItem {
        Desktop::menu_action(desktop, text.to_owned(), Action::Saves(action))
    };
    let command = |text: &str, command: Command| -> PopupMenuItem {
        item(&config.hint(text, command), SavesAction::Run(command))
    };
    let extra = |text: &str, extra: Extra| -> PopupMenuItem {
        let key = config.extra_key(extra);
        let text = key.map_or(text.to_owned(), |key| format!("{text} · {key}"));
        item(&text, SavesAction::About(extra))
    };
    let menu = if is_folder {
        menu.item(command("Import here", Command::ImportSaveFile))
    } else {
        menu.item(item(
            &config.hint("Load", Command::LoadSaveFile),
            SavesAction::Load(id),
        ))
        .item(command("Make active", Command::MarkSaveFile))
        .item(command("Replace…", Command::ReplaceSaveFile))
    };
    menu.separator()
        .item(command("Rename…", Command::Rename))
        .item(extra("Tag…", Extra::Tag))
        .item(extra("Set a detail…", Extra::Field))
        .item(extra("Add to a run…", Extra::Run))
        .item(item("Link…", SavesAction::PickLink))
        .item(command("New folder…", Command::CreateFolder))
        .item(item("Show in file manager", SavesAction::ShowFile))
        .separator()
        .item(command("Delete…", Command::DeleteFile))
}
