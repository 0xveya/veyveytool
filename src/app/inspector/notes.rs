mod detail;
use super::*;

/// Strategy notes, the open one and its editors.
#[derive(Default)]
pub(in crate::app) struct State {
    pub(in crate::app) book: NoteBook,
    /// Loading the notes from storage has started.
    loaded: bool,
    /// The notes arrived from storage (note edits wait for them).
    ready: bool,
    /// The notes could not be loaded: don't save over what's stored.
    pub(in crate::app) failed: bool,
    pub(super) open: Option<u64>,
    /// Which of them are listed.
    pub(super) kind: Kind,
    pub(super) bodies: HashMap<u64, NotesEntry>,
    pub(super) inputs: HashMap<String, InputEntry>,
    pub(super) image_draft: String,
    pub(super) video_draft: String,
    pub(super) time_draft: String,
}

/// Notes about recorded moments, all others, or both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum Kind {
    #[default]
    All,
    Strats,
    Notes,
}

#[derive(Clone, Copy)]
pub(super) enum Draft {
    Title(u64),
    Image,
    Video,
    Time,
}

impl Desktop {
    /// Follow notes storage saved under a new id (another process had taken
    /// theirs).
    pub(in crate::app) fn renumber_notes(&mut self, moved: &[(u64, u64)]) {
        if moved.is_empty() {
            return;
        }
        // Map from the ids the save started with, in one pass. Storage picks
        // new ids no note in that snapshot used; a note created since then
        // with the same id would be astronomically unlikely (random ids).
        let map: HashMap<u64, u64> = moved.iter().copied().collect();
        for note in &mut self.inspector.notes.book.notes {
            if let Some(&new) = map.get(&note.id) {
                note.id = new;
            }
        }
        if let Some(new) = self
            .inspector
            .notes
            .open
            .and_then(|id| map.get(&id).copied())
        {
            self.inspector.notes.open = Some(new);
        }
        self.fights.strats.renumber(&map);
        for &old in map.keys() {
            // Its editor sends edits to the old id; the next render builds a
            // new one from the (already edited) note.
            self.inspector.notes.bodies.remove(&old);
            self.inspector.notes.inputs.remove(&format!("title-{old}"));
        }
    }

    pub(in crate::app) fn notes_not_ready(&mut self) {
        let message = if self.inspector.notes.failed {
            "Strategy notes could not be loaded; restart to try again"
        } else {
            "Strategy notes are still loading"
        };
        self.set_status(message.into(), true);
    }

    /// Start loading the notes in the background; true once they're here.
    pub(in crate::app) fn ensure_notes(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.inspector.notes.loaded {
            self.inspector.notes.loaded = true;
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { crate::tools::load_notes() })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    match result {
                        Ok(book) => {
                            this.inspector.notes.book = book;
                            this.inspector.notes.ready = true;
                        }
                        Err(error) => {
                            this.inspector.notes.failed = true;
                            this.set_status(format!("Load strategy notes: {error:#}"), true);
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        self.inspector.notes.ready
    }

    pub(super) fn draft_input(
        &mut self,
        draft: Draft,
        value: String,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Input {
        let key = match draft {
            Draft::Title(id) => format!("title-{id}"),
            Draft::Image => "image".into(),
            Draft::Video => "video".into(),
            Draft::Time => "time".into(),
        };
        if !self.inspector.notes.inputs.contains_key(&key) {
            let state = cx.new(|cx| {
                let mut state = InputState::new(window, cx).placeholder(placeholder);
                state.set_value(value.clone(), window, cx);
                state
            });
            let subscription = cx.subscribe_in(&state, window, move |this, state, event, _, cx| {
                if let InputEvent::Change = event {
                    let value = state.read(cx).value().to_string();
                    match draft {
                        Draft::Title(id) => {
                            this.inspector
                                .notes
                                .book
                                .edit(id, |n| n.title = value.chars().take(120).collect());
                            this.schedule_save(super::super::saver::SaveTarget::StrategyNotes, cx);
                        }
                        Draft::Image => this.inspector.notes.image_draft = value,
                        Draft::Video => this.inspector.notes.video_draft = value,
                        Draft::Time => this.inspector.notes.time_draft = value,
                    }
                    cx.notify();
                }
            });
            self.inspector.notes.inputs.insert(
                key.clone(),
                InputEntry {
                    state,
                    placeholder: placeholder.into(),
                    _subscription: subscription,
                },
            );
        }
        Input::new(&self.inspector.notes.inputs[&key].state)
    }

    pub(super) fn body_editor(
        &mut self,
        title: Title,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.inspector.notes.bodies.contains_key(&id) {
            let text = self
                .inspector
                .notes
                .book
                .get(id)
                .map(|n| n.body.clone())
                .unwrap_or_default();
            let state = cx.new(|cx| {
                let mut state = gpui::component::input::TextareaState::new(window, cx).placeholder(
                    "Strategy in Markdown… link attacks with [[attack:3000]], acts with [[act:224000:1]], media with [[video:1@1:23]]",
                );
                state.set_value(text, window, cx);
                state
            });
            let subscription = cx.subscribe_in(&state, window, move |this, state, event, _, cx| {
                if let InputEvent::Change = event {
                    let value = state.read(cx).value().to_string();
                    this.inspector.notes.book.edit(id, |n| n.body = value);
                    this.schedule_save(super::super::saver::SaveTarget::StrategyNotes, cx);
                    this.refresh_reference_tokens(state, cx);
                }
            });
            self.refresh_reference_tokens(&state, cx);
            self.inspector.notes.bodies.insert(
                id,
                NotesEntry {
                    state,
                    _subscription: subscription,
                },
            );
        }
        let state = self.inspector.notes.bodies[&id].state.clone();
        let mode = self.persistence.note_mode;
        let toggle = self.note_toolbar(
            &format!("strategy-{id}"),
            super::super::saver::SaveTarget::StrategyNotes,
            None,
            cx,
        );
        let preview = mode.rendered().then(|| {
            let text = state.read(cx).value().to_string();
            let markdown = super::super::saver::markdown_with_links(&text, |inner| {
                veyveytool_notes::references(&format!("[[{inner}]]"))
                    .first()
                    .map(|r| r.label())
            });
            if text.trim().is_empty() {
                muted("Nothing written yet").into_any_element()
            } else {
                gpui::component::text::TextView::markdown(
                    SharedString::from(format!("note-md-{id}")),
                    markdown,
                )
                .into_any_element()
            }
        });
        let editor = mode.editor().then(|| {
            let desktop = cx.entity().downgrade();
            gpui::component::input::Textarea::new(&state)
                .token(|token, _, _| {
                    gpui::component::input::InputToken::new(token).text_color(rgb(ATTACK))
                })
                .on_token_click(move |event, window, cx| {
                    let token = event.token().id().to_string();
                    if let Some(desktop) = desktop.upgrade() {
                        desktop.update(cx, |this, cx| {
                            this.open_reference(title, id, &token, window, cx)
                        });
                    }
                })
                .h(dp(150.))
        });
        column()
            .gap_1()
            .child(toggle)
            .children(editor)
            .when(mode == super::super::saver::NoteMode::Live, |s| {
                s.child(div().h(dp(1.)).my_1().bg(rgb(DIVIDER)))
            })
            .children(preview)
            .into_any_element()
    }

    pub(super) fn refresh_reference_tokens(
        &mut self,
        state: &Entity<gpui::component::input::TextareaState>,
        cx: &mut Context<Self>,
    ) {
        use gpui::base::input::{InlineToken, InputContent};
        let text = state.read(cx).value().to_string();
        let mut content = InputContent::new(text.clone());
        for (i, reference) in veyveytool_notes::references(&text).into_iter().enumerate() {
            let token =
                InlineToken::new(format!("ref:{i}"), text[reference.span.clone()].to_owned())
                    .with_label(reference.label());
            if let Ok(next) = content.clone().with_token(reference.span.clone(), token) {
                content = next;
            }
        }
        state.update(cx, |state, cx| {
            let _ = state.set_tokens(content, cx);
        });
    }

    /// Follow a `[[...]]` link: attacks open their timeline, media open.
    pub(super) fn open_reference(
        &mut self,
        title: Title,
        id: u64,
        token: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(note) = self.inspector.notes.book.get(id).cloned() else {
            return;
        };
        let Some(index) = token
            .strip_prefix("ref:")
            .and_then(|i| i.parse::<usize>().ok())
        else {
            return;
        };
        let Some(reference) = note.references().into_iter().nth(index) else {
            return;
        };
        let is_media = matches!(
            reference.kind,
            ReferenceKind::Image { .. } | ReferenceKind::Video { .. }
        );
        // A strat can be read on Boss stats, whatever boss was chosen here.
        let is_elsewhere = self.context().section == Section::Fights && !is_media;
        if is_elsewhere {
            self.show_page(title, window, cx);
        }
        match reference.kind {
            ReferenceKind::Attack { chr, animation } => {
                let chr = chr.or_else(|| note.boss().filter(|_| is_elsewhere));
                if let Some(chr) = chr
                    && self.current(title).is_none_or(|data| data.enemy.chr != chr)
                {
                    self.select_model(title, chr, cx);
                }
                self.inspector_action(
                    EncounterAction::Animation(u64::from(animation)).of(title),
                    window,
                    cx,
                );
            }
            ReferenceKind::Act { battle_id, act } => self.inspector_action(
                EncounterAction::OpenBattle(battle_id, Some(act)).of(title),
                window,
                cx,
            ),
            ReferenceKind::Boss { chr } => {
                self.select_model(title, chr, cx);
            }
            ReferenceKind::Image { index } | ReferenceKind::Video { index, at: None } => self
                .inspector_action(
                    InspectorAction::OpenMedia(id, index.saturating_sub(1), None),
                    window,
                    cx,
                ),
            ReferenceKind::Video { index, at } => self.inspector_action(
                InspectorAction::OpenMedia(id, index.saturating_sub(1), at),
                window,
                cx,
            ),
        }
        cx.notify();
    }

    pub(super) fn strategy_notes_view(
        &mut self,
        title: Title,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(placeholder) = self.placeholder(title) {
            return placeholder;
        }
        let Some(data) = self.current(title) else {
            return div().into_any_element();
        };
        let chr = data.enemy.chr;
        let selected_attack = self.inspector.encounters[title]
            .playback
            .animation
            .map(|a| NoteTarget::Attack {
                chr,
                animation: a as u32,
            });
        let header = row()
            .flex_shrink_0()
            .gap_1()
            .p_2()
            .border_b_1()
            .border_color(rgb(DIVIDER))
            .child(
                card_title(
                    data.enemy
                        .names
                        .first()
                        .cloned()
                        .unwrap_or(data.enemy.model()),
                )
                .text_size(dp(13.))
                .flex_1()
                .truncate(),
            )
            .child(
                self.button(
                    "note-new",
                    "New",
                    Action::Inspector(
                        EncounterAction::NewNote(
                            std::iter::once(NoteTarget::Boss { chr })
                                .chain(selected_attack.clone())
                                .collect(),
                        )
                        .of(title),
                    ),
                    true,
                    cx,
                )
                .xsmall()
                .primary()
                .tooltip("New note on this boss (and the selected attack)"),
            )
            .child(
                self.icon_button(
                    "notes-export",
                    "copy",
                    "Export this boss's notes (path copied)",
                    Action::Inspector(EncounterAction::ExportNotes(Some(chr)).of(title)),
                    true,
                    cx,
                )
                .xsmall(),
            )
            .child(
                self.icon_button(
                    "notes-import",
                    "paste",
                    "Import a notes bundle (copy its path or JSON first)",
                    Action::Inspector(InspectorAction::ImportNotes),
                    true,
                    cx,
                )
                .xsmall(),
            );
        let body = match self.inspector.notes.open.filter(|id| {
            // Another game's note stays open for when its pane is back.
            (self.inspector.notes.book.get(*id)).is_some_and(|note| note.game == title.short())
        }) {
            Some(id) => self.note_detail(title, id, &data, window, cx),
            None => self.note_list(title, &data, selected_attack.as_ref(), cx),
        };
        let scroll = self
            .ui
            .scrolls
            .entry(format!("inspector-notes-{title:?}"))
            .or_default()
            .clone();
        column()
            .size_full()
            .child(header)
            .child(
                div()
                    .id(SharedString::from(format!(
                        "inspector-notes-body-{title:?}"
                    )))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .vertical_scrollbar(&scroll)
                    .child(body),
            )
            .into_any_element()
    }

    fn note_list(
        &self,
        title: Title,
        data: &EnemyData,
        selected_attack: Option<&NoteTarget>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let notes = self.inspector.notes.book.for_encounter(
            title.short(),
            data.enemy.chr,
            &data.enemy.key(),
        );
        let strats = notes.iter().filter(|note| note.strat.is_some()).count();
        // There is nothing to choose otherwise.
        let mixed = strats > 0 && strats < notes.len();
        let kind = self.inspector.notes.kind;
        let is_listed = |note: &&veyveytool_notes::Note| match kind {
            Kind::Strats => note.strat.is_some(),
            Kind::Notes => note.strat.is_none(),
            Kind::All => true,
        };
        let kinds = [
            (Kind::All, "All"),
            (Kind::Strats, "Strats"),
            (Kind::Notes, "Notes"),
        ];
        let kinds = kinds.map(|(one, name)| {
            let id = format!("notes-{name}");
            self.chip(id, name, InspectorAction::NoteKind(one), one == kind, cx)
                .xsmall()
        });
        column()
            .p_2()
            .gap_1()
            .when(notes.is_empty(), |list| list.child(muted("No notes yet")))
            .when(mixed, |list| list.child(row().gap_1().children(kinds)))
            .children(
                notes
                    .into_iter()
                    .filter(|note| !mixed || is_listed(note))
                    .map(|note| {
                        let about_selected =
                            selected_attack.is_some_and(|target| note.is_about(target));
                        note_card(note, about_selected, cx)
                    }),
            )
            .into_any_element()
    }
}

fn note_card(
    note: &veyveytool_notes::Note,
    about_selected: bool,
    cx: &Context<Desktop>,
) -> impl IntoElement {
    let id = note.id;
    div()
        .id(SharedString::from(format!("note-{id}")))
        .flex_shrink_0()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(rgb(if about_selected { ATTACK } else { DIVIDER }))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(HOVER)))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.inspector_action(InspectorAction::OpenNote(id), window, cx)
        }))
        .child(
            row()
                .gap_1()
                .children((note.strat.is_some()).then(|| icon("star").size(dp(13.))))
                .child(
                    label(note.title.clone())
                        .text_size(dp(13.))
                        .font_weight(FontWeight::MEDIUM),
                ),
        )
        .child(muted(note_summary(note)).text_size(dp(11.)))
        .children(
            note.body
                .lines()
                .map(plain_markdown_line)
                .find(|l| !l.is_empty())
                .map(|l| muted(l).text_size(dp(12.)).truncate()),
        )
}

/// "boss · attack 3000 · 2 media": what a note is about and holds.
fn note_summary(note: &veyveytool_notes::Note) -> String {
    note.targets
        .iter()
        .map(|t| match t {
            NoteTarget::Boss { .. } => "boss".to_owned(),
            NoteTarget::Encounter { .. } => "encounter".to_owned(),
            NoteTarget::Attack { animation, .. } => format!("attack {animation}"),
            NoteTarget::Act { act, .. } => format!("act {act}"),
        })
        .chain((!note.media.is_empty()).then(|| format!("{} media", note.media.len())))
        .collect::<Vec<_>>()
        .join(" · ")
}
