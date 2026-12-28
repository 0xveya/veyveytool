use super::import::offer_row;
use super::*;
use gpui::component::ElementExt as _;
use gpui::component::menu::DropdownMenu as _;
use widgets::{card_title, kbd, page_header, page_title};

pub(super) const ROW: f32 = 30.;
const INDENT: f32 = 18.;
pub(super) const DETAILS: f32 = 330.;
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

pub(super) fn run(command: Command) -> Action {
    Action::Saves(SavesAction::Run(command))
}

pub(super) fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// A name as the tree shows it.
pub(super) fn shown_name(node: &veyveytool_saves::Node, config: &Config) -> String {
    if config.hide_extensions
        && !node.is_folder
        && let Some((stem, _)) = node.name.rsplit_once('.')
        && !stem.is_empty()
    {
        return stem.to_owned();
    }
    node.name.clone()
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
                .when(self.workspaces.open.is_none(), |page| {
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
                .children(self.prompt_bar(false, window, cx))
                .child(self.found_view(cx))
                .children(self.saves_keys_view(cx))
                .into_any_element();
        }
        let room = self.saves.room.get();
        // The details go under the list where there's no room beside it.
        let below = room.width <= dp(DETAILS * 2.);
        let details = (!below || room.height >= dp(DETAILS * 1.5))
            .then(|| self.save_details(&view, window, cx))
            .flatten();
        let asked = (self.asked_at(details.is_some()) == Some(Place::Bar))
            .then(|| self.prompt_bar(false, window, cx))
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
                    .bottom(dp(if marked_strip { 36. } else { 8. }))
                    .px_1()
                    .rounded_md()
                    .bg(SURFACE.rgb())
                    .border_1()
                    .border_color(BORDER.rgb())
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
                        .children(self.wrong_file_bar(&view, cx))
                        .children(asked)
                        .child(tree_area)
                        .children(self.game_file_line(&view, cx)),
                )
                .children(details),
        )
        .children(self.saves_keys_view(cx))
        .into_any_element()
    }

    /// The selected row, plainer while the keys are for another pane.
    pub(super) fn selection(&self) -> gpui::Rgba {
        if self.workspaces.open.is_none() || self.saves.has_keys {
            ACCENT.alpha(0x26)
        } else {
            HOVER.rgb()
        }
    }

    fn saves_header(
        &mut self,
        view: &Arc<View>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let config = self.saves.config.clone();
        let in_workspace = self.workspaces.open.is_some() || self.shown_home_workspace().is_some();
        let narrow = self.saves.room.get().width < dp(760.);
        let mut header = if in_workspace {
            row()
                .flex_shrink_0()
                .min_h(dp(36.))
                .px_3()
                .py_1()
                .gap_2()
                .border_b_1()
                .border_color(BORDER.rgb())
                .when(narrow, |header| header.flex_wrap())
        } else {
            page_header().when(narrow, |header| {
                header.h_auto().min_h(dp(52.)).py_2().flex_wrap()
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
            .child(self.icon_button(
                "saves-new-folder",
                "folder-add",
                config.hint("New folder", Command::CreateFolder),
                run(Command::CreateFolder),
                view.profile.is_some(),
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
        let thing = match list {
            List::Profiles => {
                (view.profile).and_then(|profile| veyveytool_saves::icons::profile(view, profile))
            }
            List::Runs => self.open_run().map(|run| icons::run(&run.key)),
            List::Games => None,
        };
        let chosen = thing.and_then(|thing| self.chosen_icon(&thing, 20.));
        let button = icons::named(Button::new(id), chosen, name)
            .accessibility_label(format!("{what}: {name}"))
            .tooltip(tooltip);
        if is_long {
            return button
                .dropdown_caret(true)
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
        let mut choices: Vec<_> = (rows.into_iter())
            .map(|(name, action, open)| Choice::new(name, Action::Saves(action)).checked(open))
            .collect();
        choices.push(Choice::Line);
        let extras = self.list_actions(list).into_iter();
        choices.extend(extras.map(|(name, action)| Choice::new(name, Action::Saves(action))));
        Self::choose_with(button, Anchor::TopLeft, choices, cx)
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
                actions.push(("Add another game".into(), SavesAction::ChooseFile(None)));
                if let Some(row) = view.game_row() {
                    let name = &row.name;
                    actions.extend([
                        (
                            format!("Change save file of {name}"),
                            SavesAction::ChooseFile(Some(row.id)),
                        ),
                        (format!("Rename {name}"), SavesAction::RenameGame(row.id)),
                        (format!("Delete {name}"), SavesAction::DeleteGame(row.id)),
                    ]);
                }
            }
            List::Profiles => {
                actions.push(("New profile".into(), SavesAction::NewProfile));
                if let Some(row) = view.profile_row() {
                    let name = &row.name;
                    actions
                        .extend([(format!("Rename {name}"), SavesAction::RenameProfile(row.id))]);
                    let icon = veyveytool_saves::icons::profile(view, row.id).map(|thing| {
                        let change = SavesAction::ChangeIcon(thing);
                        (format!("Change icon of {name}"), change)
                    });
                    actions.extend(icon);
                    actions
                        .extend([(format!("Delete {name}"), SavesAction::DeleteProfile(row.id))]);
                }
            }
            List::Runs => {
                actions.push(("New run".into(), SavesAction::NewRun));
                actions.push(("Import splits".into(), SavesAction::ImportSplits));
                if let Some(run) = self.open_run() {
                    let (name, key) = (&run.name, &run.key);
                    actions.extend([
                        (
                            format!("Rename {name}"),
                            SavesAction::RenameRun(key.clone()),
                        ),
                        (
                            format!("Change icon of {name}"),
                            SavesAction::ChangeIcon(icons::run(key)),
                        ),
                        (
                            format!("Delete {name}"),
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
                    .icon(icon(glyph).size(dp(14.)))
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
                Action::Saves(SavesAction::EditSplits(!self.saves.run_list.editing)),
                true,
                cx,
            )
            .selected(self.saves.run_list.editing),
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
            .ui
            .inputs
            .get(&filter_key)
            .is_some_and(|entry| entry.state.read(cx).focus_handle(cx).is_focused(window));
        let show_input = !narrow || is_filtered || has_text || focused;
        let tip = "Like  #hitless  boss:sif  -weapon:club  ng:0  level:<40  run:any%  \
                   killed:quelaag  has:note";
        row()
            .gap_1()
            .when(show_input, |line| {
                line.w(dp(270.)).min_w(dp(120.)).flex_shrink(1.)
            })
            .child(
                div()
                    .id("saves-filter")
                    .flex_1()
                    .min_w_0()
                    .when(!show_input, |input| input.hidden())
                    .tooltip(move |window, cx| crate::app::widgets::tip(tip, window, cx))
                    .child(input.small().when(is_filtered, |input| {
                        input.suffix(muted(matches.to_string()).text_size(dp(12.)))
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
                if has_saves {
                    menu = menu
                        .item(item(
                            "Load a random save",
                            SavesAction::Run(Command::LoadRandomSaveFile),
                        ))
                        .item(item(
                            "Find in every profile",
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
                        "Import from a folder",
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
                .text_size(dp(12.))
                .text_color(danger)
                .tooltip(move |window, cx| crate::app::widgets::tip(text.clone(), window, cx))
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
            .child(icon("saves").size(dp(28.)).text_color(MUTED.rgb()))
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
        let mut list = column().w(dp(560.)).max_w_full().gap_6();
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
                    "Choose a save file",
                    Action::Saves(SavesAction::ChooseFile(None)),
                    true,
                    cx,
                ))
                .child(self.button(
                    "saves-import-folder",
                    "Import from a folder",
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
}

#[cfg(test)]
mod tests {
    use super::{Config, fixture::Library, shown_name};

    #[test]
    fn only_the_extension_of_a_save_is_hidden() {
        let mut library = Library::new();
        let folder = library.folder("v1.0");
        let save = library.save(None, "a.b.sl2");
        let view = library.view();
        let mut config = Config::default();
        let shown = |id, config: &Config| shown_name(view.node(id).unwrap(), config);
        assert_eq!(shown(save, &config), "a.b.sl2");
        config.hide_extensions = true;
        assert_eq!(shown(save, &config), "a.b");
        assert_eq!(shown(folder, &config), "v1.0");
    }
}
