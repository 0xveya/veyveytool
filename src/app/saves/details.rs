//! The details of the selected save or folder.
use super::{
    about::{field_name, field_value, pair_of},
    prompt::{Place, Prompt},
    runs::RunRow,
    view::{DETAILS, counted, shown_name},
    *,
};
use gpui::component::menu::DropdownMenu as _;
use veyveytool_saves::{
    Node, filter,
    import::size,
    meta::{Field as Detail, FieldEdit, Meta, TAG_KEY},
};
use widgets::card_title;

pub(in crate::app) fn link_glyph(link: &Link) -> &'static str {
    match &*link.kind {
        "place" => "map",
        "item" | "loadout" => "items",
        "graces" => "travel",
        _ => "dashboard",
    }
}

/// The line under the name: how many saves a folder has, or what's known of a
/// save's file.
fn entry_state(
    view: &View,
    node: &Node,
    file: Option<(u64, Option<SystemTime>)>,
) -> Option<String> {
    if node.is_folder {
        let index = view.position(node.id)?;
        let inside = view.nodes[index + 1..node.end].iter();
        let saves = inside.filter(|node| !node.is_folder).count();
        return Some(counted(saves, "save", "saves"));
    }
    let active = (view.active_save == Some(node.id)).then_some("Active".to_owned());
    let (bytes, modified) = file.unzip();
    let modified = (modified.flatten())
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|time| veyveytool_core::events::date(time.as_millis() as i64));
    let is_read_only = node.meta.as_ref().is_some_and(|meta| meta.read_only);
    let read_only = is_read_only.then_some("Read-only".to_owned());
    let state: Vec<_> = [active, read_only, bytes.map(size), modified]
        .into_iter()
        .flatten()
        .collect();
    (!state.is_empty()).then(|| state.join(" · "))
}

/// The parts of the details that aren't shown, as nothing is in them yet.
fn missing_details(
    meta: &Meta,
    can_switch: bool,
    has_icon: bool,
) -> Vec<(&'static str, SavesAction)> {
    [
        (
            meta.fields().is_empty(),
            "Detail",
            SavesAction::About(Extra::Field),
        ),
        (meta.tags.is_empty(), "Tag", SavesAction::About(Extra::Tag)),
        (
            meta.runs.is_empty(),
            "Run split",
            SavesAction::About(Extra::Run),
        ),
        (
            meta.links.is_empty(),
            "Link to a place or item",
            SavesAction::PickLink,
        ),
        (
            meta.settings.is_empty() && can_switch,
            "Setting when loaded",
            SavesAction::PickSwitch,
        ),
        (!has_icon, "Icon", SavesAction::About(Extra::Icon)),
    ]
    .into_iter()
    .filter_map(|(is_missing, text, action)| is_missing.then_some((text, action)))
    .collect()
}

fn fact(name: &str, value: &str) -> Div {
    row()
        .gap_3()
        .text_size(dp(13.))
        .child(muted(name.to_owned()).flex_shrink_0())
        .child(div().flex_1())
        .child(label(value.to_owned()).truncate())
}

/// Who the save was made with, and where.
fn character(meta: &Meta) -> Option<Div> {
    let taken = meta.snapshot.as_ref();
    if taken.is_none() && meta.character.is_none() {
        return None;
    }
    let mut body = column().gap_1().child(card_title("Character"));
    if let Some(character) = &meta.character {
        let seconds = character.play_time;
        let play_time = format!("{}:{:02}", seconds / 3600, seconds / 60 % 60);
        body = (body.child(fact("Name", &character.name))).child(fact("Play time", &play_time));
    }
    let Some(taken) = taken else {
        return Some(body);
    };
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
                        crate::app::widgets::tip(names.clone(), window, cx)
                    })
                }),
        );
    }
    let mut stats = div().flex().flex_wrap().gap_x_4();
    for (name, value) in &taken.stats {
        stats = stats.child(fact(name, value).w(dp(136.)));
    }
    let saved = veyveytool_core::events::date(taken.at_ms as i64);
    Some(body.child(fact("Saved", &saved)).child(stats))
}

impl Desktop {
    pub(super) fn save_details(
        &mut self,
        view: &Arc<View>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.open_run().is_some() {
            match &self.saves.run_list.row {
                Some(RunRow::Save { save, .. }) if self.saves.tree.selected == Some(*save) => {}
                Some(RunRow::Split(_)) => {
                    let body = self.split_details(cx)?;
                    return Some(self.details_pane(body));
                }
                _ => return None,
            }
        }
        let node = self.saves.tree.node(view)?;
        let id = node.id;
        let info = (self.saves.info).filter(|(entry, ..)| *entry == id);
        let state = entry_state(
            view,
            node,
            info.map(|(_, bytes, modified)| (bytes, modified)),
        );
        let is_asked = self.asked_at(true) == Some(Place::Details);
        let is_text = self.saves.prompt.as_ref().is_some_and(Prompt::is_text);
        let name = (is_asked && is_text).then(|| self.name_input(window, cx));
        let question = is_asked.then(|| self.details_question(cx)).flatten();
        let changes = question.is_none().then(|| self.change_buttons(cx));
        let buttons =
            question.or_else(|| (!node.is_folder).then(|| self.save_buttons(view, id, cx)));
        let title = column()
            .flex_1()
            .gap_1()
            .child(
                row()
                    .gap_2()
                    .children(self.icon_of_details(id, cx))
                    .child(match name {
                        Some(name) => name.into_any_element(),
                        None => card_title(shown_name(node, &self.saves.config))
                            .truncate()
                            .into_any_element(),
                    }),
            )
            .children(state.map(|text| muted(text).text_size(dp(12.))));
        let meta = node.meta.clone().unwrap_or_default();
        let has_fields = !meta.fields().is_empty();
        let body = column()
            .gap_3()
            .p_4()
            .child(
                row()
                    .items_start()
                    .gap_1()
                    .child(title)
                    .children(changes.into_iter().flatten()),
            )
            .children(buttons)
            .children(self.save_switches(view, id, cx))
            .children(has_fields.then(|| self.save_fields(id, node.is_folder, &meta, cx)))
            .children((!meta.tags.is_empty()).then(|| self.save_tags(id, &meta, cx)))
            .children((!meta.runs.is_empty()).then(|| self.save_runs(id, &meta, cx)))
            .children((!meta.links.is_empty()).then(|| self.save_links(id, &meta, cx)))
            .children(self.add_details(node, &meta, cx))
            .child(self.save_note(id, meta.note.clone(), window, cx))
            .children(
                (!node.is_folder)
                    .then(|| self.save_fights(id, cx))
                    .flatten(),
            )
            .children(character(&meta))
            .when(!meta.other.is_empty(), |body| {
                let rows = meta.other.iter().map(|(key, value)| fact(key, value));
                body.child(
                    column()
                        .gap_1()
                        .child(card_title("Other apps"))
                        .children(rows.collect::<Vec<_>>()),
                )
            });
        Some(self.details_pane(body))
    }

    /// The icon of the entry, which changes it.
    fn icon_of_details(&self, id: EntryId, cx: &Context<Self>) -> Option<Button> {
        let shown = self.chosen_entry_icon(id, 26.)?;
        let key = self.saves.config.extra_key(Extra::Icon);
        let tooltip = key.map_or("Change icon".to_owned(), |key| {
            format!("Change icon · {key}")
        });
        let change = Action::Saves(SavesAction::About(Extra::Icon));
        Some(
            self.button("save-icon", "", change, true, cx)
                .ghost()
                .small()
                .child(shown)
                .accessibility_label("Change icon")
                .tooltip(tooltip),
        )
    }

    /// Whether the attached game is the one the saves are of.
    fn is_attached_to_library(&self) -> bool {
        self.snapshot.connection.is_some()
            && self.snapshot.game.is_some()
            && self.snapshot.game == self.saves_game()
    }

    fn save_buttons(&self, view: &View, save: EntryId, cx: &Context<Self>) -> Div {
        let config = &self.saves.config;
        let has_file = view.save_file.is_some();
        let load = Action::Saves(SavesAction::Load(save));
        let replace = Action::Saves(SavesAction::InDetails(Command::ReplaceSaveFile));
        row()
            .gap_2()
            .child(
                self.button("save-load", "Load", load, has_file, cx)
                    .primary()
                    .tooltip(config.hint("Copy over the game's save", Command::LoadSaveFile)),
            )
            .child(
                self.button("save-replace", "Replace", replace, has_file, cx)
                    .tooltip(config.hint("Replace with the game's save", Command::ReplaceSaveFile)),
            )
    }

    fn change_buttons(&self, cx: &Context<Self>) -> [Button; 2] {
        [
            ("save-rename", "edit", "Rename", Command::Rename),
            ("save-delete", "delete", "Delete", Command::DeleteFile),
        ]
        .map(|(id, glyph, text, command)| {
            let hint = self.saves.config.hint(text, command);
            let action = Action::Saves(SavesAction::InDetails(command));
            self.icon_button(id, glyph, hint, action, true, cx).small()
        })
    }

    /// What can still be said about the entry, in one menu, and the button
    /// that asks the game.
    fn add_details(&self, node: &Node, meta: &Meta, cx: &Context<Self>) -> Option<Div> {
        let id = node.id;
        let has_icon = veyveytool_saves::icons::entry(&self.saves.view, id)
            .is_some_and(|thing| self.icons.all.has(&thing));
        let missing = missing_details(meta, self.has_switches(), has_icon);
        let can_read = meta.fields().is_empty() && !node.is_folder && self.is_attached_to_library();
        if missing.is_empty() && !can_read {
            return None;
        }
        let desktop = cx.entity();
        let mut add_row = row().gap_2();
        if !missing.is_empty() {
            add_row = add_row.child(
                Button::new("save-add-meta")
                    .label("Add")
                    .icon(icon("add").size(dp(14.)))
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
        if can_read {
            add_row = add_row.child(self.icon_button(
                "save-reread-empty",
                "refresh",
                "Read details from the game",
                Action::Saves(SavesAction::Reread(id)),
                true,
                cx,
            ));
        }
        Some(add_row)
    }

    fn details_pane(&mut self, body: Div) -> AnyElement {
        let scroll = self
            .ui
            .scrolls
            .entry("save-details".into())
            .or_default()
            .clone();
        let pane = if self.saves.room.get().width <= dp(DETAILS * 2.) {
            div().w_full().h(relative(0.45)).border_t_1()
        } else {
            div().w(dp(DETAILS)).h_full().border_l_1()
        };
        pane.relative()
            .flex_shrink_0()
            .border_color(BORDER.rgb())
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
            .children((edited > 1).then(|| muted(format!("{edited} marked")).text_size(dp(12.))))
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
        if !is_folder && self.is_attached_to_library() {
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
            .h(dp(26.))
            .text_size(dp(13.))
            .child(muted(name.clone()).w(dp(76.)).flex_shrink_0().truncate())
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
            let run = self.saves.runs.get(&pair.run);
            // The names it has now, as the save may still have older ones.
            let now = run.map(|run| pair_of(run, run.split(&pair.split)));
            let now = now.filter(|now| now.split == pair.split);
            let name = now.as_ref().unwrap_or(pair).label();
            row()
                .gap_1()
                .child(
                    self.button(
                        format!("save-run-{index}"),
                        "",
                        Action::Saves(SavesAction::ShowRun(Some(pair.run.clone()))),
                        run.is_some(),
                        cx,
                    )
                    .ghost()
                    .small()
                    .flex_1()
                    .min_w_0()
                    .accessibility_label(name.clone())
                    .child(row().w_full().child(label(name.clone()).truncate())),
                )
                .child(
                    self.icon_button(
                        format!("save-unpair-{index}"),
                        "close",
                        format!("Remove from {name}"),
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

    /// An editor for the entry's note, which sends what's typed in it once that
    /// settles.
    fn open_note(
        &mut self,
        entry: EntryId,
        stored: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> NoteEditor {
        let state = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).placeholder("Note");
            state.set_value(stored.clone(), window, cx);
            state
        });
        let subscription = cx.subscribe_in(
            &state,
            window,
            move |this, state, event: &InputEvent, _, cx| match event {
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
                    let about = this.about_save(entry);
                    this.refresh_note(state, about, cx);
                }
                InputEvent::Blur => this.saves.send_note(),
                _ => {}
            },
        );
        self.refresh_note(&state, self.about_save(entry), cx);
        NoteEditor {
            entry,
            state,
            stored,
            unsent: None,
            _subscription: subscription,
        }
    }

    fn save_links(&self, id: EntryId, meta: &Meta, cx: &Context<Self>) -> Div {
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
        for (index, link) in meta.links.iter().enumerate() {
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
                                .child(icon(link_glyph(link)).size(dp(15.)).text_color(MUTED.rgb()))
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
        bound
    }

    fn save_note(
        &mut self,
        entry: EntryId,
        stored: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if (self.saves.note.as_ref()).is_none_or(|note| note.entry != entry) {
            self.saves.send_note();
            self.saves.note = Some(self.open_note(entry, stored.clone(), window, cx));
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
                self.refresh_note(&state, self.about_save(entry), cx);
            }
        }
        column()
            .gap_1()
            .child(
                row()
                    .child(card_title("Notes").flex_1())
                    .child(self.note_file_buttons("save", None, cx))
                    .child(
                        self.button(
                            "save-note-link",
                            "Insert link",
                            Action::Saves(SavesAction::PickNoteLink),
                            true,
                            cx,
                        )
                        .ghost()
                        .xsmall()
                        .tooltip("Link to a place or item, written as [[its name]]"),
                    ),
            )
            .child(self.note_editor(&state, EditorSize::Height(130.), window, cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Meta, entry_state, fixture::Library, missing_details};
    use veyveytool_saves::meta::{Pair, Setting};

    #[test]
    fn a_folder_counts_the_saves_in_all_of_it() {
        let mut library = Library::new();
        let folder = library.folder("Any%");
        library.save(Some(folder), "a");
        library.save(Some(folder), "b");
        library.save(None, "outside");
        let empty = library.folder("Empty");
        let view = library.view();
        let state = |id| entry_state(&view, view.node(id).unwrap(), None);
        assert_eq!(state(folder).as_deref(), Some("2 saves"));
        assert_eq!(state(empty).as_deref(), Some("0 saves"));
    }

    #[test]
    fn a_save_says_only_what_is_known() {
        let mut library = Library::new();
        let [idle, active] = ["a", "b"].map(|name| library.save(None, name));
        library.organizer.mark(active).unwrap();
        let view = library.view();
        let state = |id, file| entry_state(&view, view.node(id).unwrap(), file);
        assert_eq!(state(idle, None), None);
        assert_eq!(state(active, None).as_deref(), Some("Active"));
        assert_eq!(
            state(active, Some((2048, None))).as_deref(),
            Some("Active · 2 KB")
        );
    }

    #[test]
    fn only_empty_parts_are_offered_to_add() {
        let names = |meta: &Meta, has_icon| {
            let missing = missing_details(meta, true, has_icon).into_iter();
            missing.map(|(text, _)| text).collect::<Vec<_>>()
        };
        let mut meta = Meta::default();
        assert_eq!(
            names(&meta, false),
            [
                "Detail",
                "Tag",
                "Run split",
                "Link to a place or item",
                "Setting when loaded",
                "Icon"
            ]
        );
        meta.tags = ["hitless".to_owned()].into_iter().collect();
        meta.runs = vec![Pair::default()];
        meta.settings = vec![Setting::new("no-death", true)];
        assert_eq!(names(&meta, true), ["Detail", "Link to a place or item"]);
    }
}
