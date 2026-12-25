//! The tree of saves and folders.
use super::{
    drag::{Dragged, What},
    prompt::{Place, Prompt},
    runs::summary,
    view::{ROW, counted, indent, run, shown_name},
    *,
};
use gpui::component::menu::{ContextMenuExt as _, PopupMenu};

fn entry_menu(
    menu: PopupMenu,
    desktop: &Entity<Desktop>,
    config: &Config,
    id: EntryId,
    // The saves to lock or not, and whether they are; `None` if the game
    // can't have that.
    lock: Option<(Rc<[EntryId]>, bool)>,
    is_folder: bool,
) -> PopupMenu {
    let item = |text: &'static str, keys: Option<String>, action: SavesAction| {
        Desktop::menu_action_with_keys(desktop, text, keys, Action::Saves(action))
    };
    let run = |text, command: Command, action| {
        item(
            text,
            config.keys(command).next().map(ToString::to_string),
            action,
        )
    };
    let command = |text, command: Command| run(text, command, SavesAction::Run(command));
    let extra = |text, extra: Extra| {
        let keys = config.extra_key(extra).map(|key| key.to_string());
        item(text, keys, SavesAction::About(extra))
    };
    let menu = if is_folder {
        menu.item(command(
            "Copy the game's save here",
            Command::ImportSaveFile,
        ))
        .item(command("New folder", Command::CreateFolder))
    } else {
        menu.item(run(
            "Load into the game",
            Command::LoadSaveFile,
            SavesAction::Load(id),
        ))
        .item(command("Make active", Command::MarkSaveFile))
        .item(command(
            "Replace with the game's save",
            Command::ReplaceSaveFile,
        ))
    };
    let menu = (menu.separator()).item(command("Rename", Command::Rename));
    let menu = match lock {
        Some((saves, is_locked)) => menu.item(
            item("Read-only", None, SavesAction::LockSaves(saves, !is_locked)).checked(is_locked),
        ),
        None => menu,
    };
    menu.item(extra("Tag", Extra::Tag))
        .item(extra("Set a detail", Extra::Field))
        .item(extra("Add to a run", Extra::Run))
        .item(extra("Change icon…", Extra::Icon))
        .item(item(
            "Link to a place, item or workspace",
            None,
            SavesAction::PickLink,
        ))
        .item(item("Setting when loaded", None, SavesAction::PickSwitch))
        .item(item("Show in file manager", None, SavesAction::ShowFile))
        .separator()
        .item(command("Delete", Command::DeleteFile))
}

/// An entry and the folders it's in.
fn within(view: &View, index: usize) -> impl Iterator<Item = usize> {
    std::iter::successors(Some(index), |at| view.nodes[*at].parent)
}

impl Desktop {
    pub(super) fn saves_tree(&mut self, view: &Arc<View>, cx: &mut Context<Self>) -> AnyElement {
        if view.nodes.is_empty() {
            return self.empty_tree(view.profile.is_some(), cx);
        }
        if self.saves.tree.rows.is_empty() {
            return column()
                .flex_1()
                .items_center()
                .justify_center()
                .child(muted("No saves match"))
                .into_any_element();
        }
        let scroll = self.ui.lists.entry("saves".into()).or_default().clone();
        let nodes = view.clone();
        let list = uniform_list(
            "saves-tree",
            self.saves.tree.rows.len(),
            cx.processor(
                move |this,
                      range: std::ops::Range<usize>,
                      window: &mut Window,
                      cx: &mut Context<Self>| {
                    let mut asked = this.row_question(window, cx);
                    // Worked out once, as every marked row drags all of them.
                    let marked: Rc<[EntryId]> = this.saves.tree.marked(&nodes).into();
                    range
                        .filter_map(|row| {
                            let index = *this.saves.tree.rows.get(row)?;
                            let id = nodes.nodes[index].id;
                            let asks = asked.take_if(|(entry, _)| *entry == id);
                            let asks = asks.map(|(_, asks)| asks);
                            Some(this.save_row(&nodes, (row, index), &marked, asks, cx))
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
                    .h(dp(28.))
                    .px_4()
                    .gap_2()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(SURFACE))
                    .child(
                        muted(format!("{marked_count} marked"))
                            .text_size(dp(12.))
                            .flex_1(),
                    )
                    .child(
                        self.button("saves-clear-marks", "Clear", run(Command::Reset), true, cx)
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
        asks: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let accent = self.ui.appearance.accent();
        let node = &view.nodes[index];
        let id = node.id;
        let tree = &self.saves.tree;
        let selected = tree.selected == Some(id);
        let marked = tree.marked.contains(&id);
        let active = view.active_save == Some(id);
        let is_folder = node.is_folder;
        let open = is_folder && tree.is_open(id);
        // What the open question is about.
        let to_delete = matches!(&self.saves.prompt, Some(Prompt::Delete(all))
            if within(view, index).any(|at| all.contains(&view.nodes[at].id)));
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
            icon: Some(if is_folder { "folder" } else { "saves" }),
            grab: px(0.),
        };
        let meta = node.meta.as_deref();
        let is_read_only = meta.is_some_and(|meta| meta.read_only);
        let show_summary = self.saves.room.get().width >= dp(340.);
        let summary = show_summary.then(|| meta.and_then(summary)).flatten();
        let has_note = meta.is_some_and(|meta| !meta.note.is_empty());
        let desktop = cx.entity();
        let menu_config = self.saves.config.clone();
        let can_lock = !is_folder && view.known.is_none_or(|known| known.read_only);
        let lock = can_lock.then(|| {
            let entries = if marked {
                all_marked.clone()
            } else {
                Rc::new([id])
            };
            (entries, is_read_only)
        });
        let guides = (0..node.depth).map(|level| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(dp(indent(level) + 7.))
                .w(dp(1.))
                .bg(rgb(DIVIDER))
        });
        let shown = row()
            .id(SharedString::from(format!("save-{id:?}")))
            .relative()
            .w_full()
            .h(dp(ROW))
            .pl(dp(indent(node.depth)))
            .pr_4()
            .gap_2()
            .cursor_pointer()
            .children(guides)
            .map(|row| {
                if self.is_drop_row(at) {
                    row.bg(landing(accent))
                } else if to_delete {
                    row.bg(Theme::global(cx).danger.opacity(0.14))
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
            .child(self.fold_button(id, is_folder.then_some(open), cx))
            .child(self.entry_icon(id, is_folder, active))
            .when(marked, |this| {
                this.child(
                    icon("check")
                        .size(dp(13.))
                        .flex_shrink_0()
                        .text_color(rgb(accent)),
                )
            });
        // Clicks are for what it asks, not for the row.
        if let Some(asks) = asks {
            return shown.child(asks).into_any_element();
        }
        shown
            .child(label(name).truncate().flex_shrink_1().when(active, |this| {
                this.text_color(rgb(accent)).font_weight(FontWeight::MEDIUM)
            }))
            .when(active, |this| {
                this.child(
                    div()
                        .size(dp(6.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(rgb(accent)),
                )
            })
            .child(div().flex_1())
            .when(is_read_only, |this| {
                this.child(icon("lock").size(dp(13.)).text_color(rgb(MUTED)))
            })
            .when(has_note, |this| {
                this.child(icon("events").size(dp(13.)).text_color(rgb(MUTED)))
            })
            .children(summary.map(|summary| {
                muted(summary)
                    .text_size(dp(12.))
                    .max_w(relative(0.45))
                    .truncate()
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    let view = this.saves.view.clone();
                    this.saves.tree.select(&view, id);
                    this.selected_save(cx);
                    window.focus(&this.ui.focus, cx);
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.save_clicked(id, event, window, cx);
            }))
            .on_drag(dragged, |dragged: &Dragged, grab, _, cx| {
                dragged.carried(grab, cx)
            })
            .context_menu(move |menu, _, _| {
                let lock = lock.clone();
                entry_menu(menu, &desktop, &menu_config, id, lock, is_folder)
            })
            .into_any_element()
    }

    /// The icon of an entry in a list. One that was chosen is larger, but takes
    /// no more room, so names line up.
    pub(super) fn entry_icon(&self, id: EntryId, is_folder: bool, active: bool) -> Div {
        let color = if active {
            self.ui.appearance.accent()
        } else {
            MUTED
        };
        let place = row()
            .size(dp(16.))
            .flex_shrink_0()
            .justify_center()
            .text_color(rgb(color));
        if let Some(chosen) = self.chosen_entry_icon(id, 22.) {
            return place.child(chosen);
        }
        place.child(icon(if is_folder { "folder" } else { "saves" }).size(dp(16.)))
    }

    pub(super) fn chosen_entry_icon(&self, id: EntryId, side: f32) -> Option<AnyElement> {
        if self.icons.all.is_empty() {
            return None;
        }
        let thing = veyveytool_saves::icons::entry(&self.saves.view, id)?;
        self.chosen_icon(&thing, side)
    }

    fn empty_tree(&self, has_profile: bool, cx: &Context<Self>) -> AnyElement {
        column()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .child(muted(if !has_profile {
                "No profiles"
            } else {
                "No saves"
            }))
            .when(!has_profile, |this| {
                this.child(self.button(
                    "saves-new-profile",
                    "New profile",
                    Action::Saves(SavesAction::NewProfile),
                    true,
                    cx,
                ))
            })
            .into_any_element()
    }

    /// The arrow before a folder, which is `open` or not; a save has the room.
    fn fold_button(
        &self,
        id: EntryId,
        open: Option<bool>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .id(SharedString::from(format!("save-fold-{id:?}")))
            .size(dp(16.))
            .flex_shrink_0()
            .when_some(open, |this, open| {
                this.child(
                    icon(if open { "expand" } else { "chevron" })
                        .size(dp(16.))
                        .text_color(rgb(MUTED)),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    let view = this.saves.view.clone();
                    this.saves.tree.toggle(&view, id);
                    window.focus(&this.ui.focus, cx);
                    cx.stop_propagation();
                    cx.notify();
                }))
            })
    }

    fn save_clicked(
        &mut self,
        id: EntryId,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.saves.view.clone();
        window.focus(&self.ui.focus, cx);
        // What another row asked is given up.
        if matches!(self.saves.asked, Place::Row(_)) {
            self.saves.prompt = None;
        }
        if event.modifiers().secondary(cx) && !self.saves.tree.marked.remove(&id) {
            self.saves.tree.marked.insert(id);
        }
        let changed = self.saves.tree.selected != Some(id);
        self.saves.tree.select(&view, id);
        self.selected_save(cx);
        if changed {
            self.auto_mark_selected();
        }
        if event.click_count() == 2 {
            if view.node(id).is_some_and(|node| node.is_folder) {
                self.saves.tree.toggle(&view, id);
            } else {
                self.saves_action(SavesAction::Load(id), window, cx);
            }
        }
        cx.notify();
    }
}
