mod detail;
use super::*;
use crate::app::notes::{Picture, Suggestion};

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
    attacks: HashMap<(Title, u32, u64), Option<Attack>>,
    generation: u64,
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
    pub(in crate::app) fn strategy_import_ready(&self) -> bool {
        let notes = &self.inspector.notes;
        (!notes.loaded || notes.ready) && self.labels_ready_for_import()
    }

    pub(in crate::app) fn install_strategy_notes(
        &mut self,
        notes: Vec<veyveytool_notes::Note>,
        labels: Vec<veyveytool_labels::Entry>,
    ) {
        let state = &mut self.inspector.notes;
        state.book.notes = notes;
        state.loaded = true;
        state.ready = true;
        state.bodies.clear();
        state.inputs.clear();
        state.open = state.open.filter(|id| state.book.get(*id).is_some());
        self.inspector.labels.book.entries = labels;
        self.inspector.notes.attacks.clear();
        self.labels_changed();
    }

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
                            this.reload_note_search();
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
                let mut state =
                    gpui::component::input::TextareaState::new(window, cx).placeholder("Notes");
                state.set_value(text, window, cx);
                state
            });
            let subscription = cx.subscribe_in(&state, window, move |this, state, event, _, cx| {
                if let InputEvent::Change = event {
                    let value = state.read(cx).value().to_string();
                    this.inspector.notes.book.edit(id, |n| n.body = value);
                    this.schedule_save(super::super::saver::SaveTarget::StrategyNotes, cx);
                    this.refresh_note(state, about_note(title, id), cx);
                }
            });
            self.refresh_note(&state, about_note(title, id), cx);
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
            Some(
                self.note_file_buttons(
                    &format!("strategy-{id}"),
                    Some(veyveytool_note_files::Selection::Note(id)),
                    cx,
                )
                .into_any_element(),
            ),
            cx,
        );
        let preview = mode.rendered().then(|| self.rendered_note(&state, cx));
        let editor =
            (mode.editor()).then(|| self.note_editor(&state, EditorSize::Height(150.), window, cx));
        column()
            .gap_1()
            .child(toggle)
            .children(editor)
            .when(mode == super::super::saver::NoteMode::Live, |s| {
                s.child(div().h(dp(1.)).my_1().bg(DIVIDER.rgb()))
            })
            .children(preview)
            .into_any_element()
    }

    /// What a link of this note to an attack, an act or its media is called.
    pub(in crate::app) fn reference_name(
        &self,
        title: Title,
        id: u64,
        inner: &str,
    ) -> Option<String> {
        let reference = veyveytool_notes::references(&format!("[[{inner}]]")).pop()?;
        let name = || {
            let data = self.current(title)?;
            match reference.kind {
                ReferenceKind::Attack { chr, animation } => {
                    let chr = chr.or_else(|| self.inspector.notes.book.get(id)?.boss());
                    let animation = u64::from(animation);
                    self.attack_name(title, &data, animation)
                        .filter(|_| chr == Some(data.enemy.chr))
                }
                ReferenceKind::Act { battle_id, act } => {
                    let game = game_of(title)?;
                    let key = self.act_key(game, &data, battle_id);
                    self.act_name(game, &key, act).map(ToOwned::to_owned)
                }
                ReferenceKind::Boss { chr } => title.character_name(chr).map(ToOwned::to_owned),
                ReferenceKind::Image { .. } | ReferenceKind::Video { .. } => None,
            }
        };
        Some(name().unwrap_or_else(|| reference.label()))
    }

    /// The attacks and acts of the boss, and what's attached to the note.
    pub(in crate::app) fn reference_suggestions(&self, title: Title, id: u64) -> Vec<Suggestion> {
        let mut found = Vec::new();
        let note = self.inspector.notes.book.get(id);
        let media = note
            .into_iter()
            .flat_map(|note| note.media.iter().enumerate());
        found.extend(media.map(|(index, media)| {
            let (kind, icon) = match media {
                Media::Image { .. } => ("image", "image"),
                Media::Video { .. } => ("video", "videocam"),
            };
            let detail = format!("{kind} {}", index + 1);
            Suggestion {
                name: match media.caption() {
                    "" => detail.clone(),
                    caption => caption.to_owned(),
                },
                link: format!("{kind}:{}", index + 1),
                detail,
                picture: Picture::Icon(format!("material/{icon}")),
            }
        }));
        let boss = note.and_then(veyveytool_notes::Note::boss);
        let Some(data) = self
            .current(title)
            .filter(|data| boss.is_none_or(|boss| boss == data.enemy.chr))
        else {
            return found;
        };
        found.extend(data.attacks().into_keys().map(|attack| Suggestion {
            name: self.attack_words(title, &data, &[u64::from(attack)]),
            detail: format!("attack {attack}"),
            link: format!("attack:{attack}"),
            picture: Picture::Attack(title, u64::from(attack)),
        }));
        let Some(game) = game_of(title) else {
            return found;
        };
        for script in &data.scripts {
            let key = self.act_key(game, &data, script.battle_id);
            found.extend(script.acts.iter().map(|act| {
                let detail = format!("act {} · {}", act.number, script.battle_id);
                let name = self.act_name(game, &key, act.number);
                Suggestion {
                    name: name.map_or_else(|| format!("Act {}", act.number), ToOwned::to_owned),
                    detail,
                    link: format!("act:{}:{}", script.battle_id, act.number),
                    picture: match act.attacks.first() {
                        Some(attack) => Picture::Attack(title, u64::from(attack.animation)),
                        None => Picture::Icon("material/flow".into()),
                    },
                }
            }));
        }
        found
    }

    #[cfg(not(feature = "viewer3d"))]
    pub(in crate::app) fn suggestion_picture(&self, _: Title, _: u64) -> AnyElement {
        div().into_any_element()
    }

    #[cfg(feature = "viewer3d")]
    pub(in crate::app) fn suggestion_picture(&self, title: Title, animation: u64) -> AnyElement {
        match self.current(title) {
            Some(data) => (self.act_thumbnail(title, &data, Some(animation)))
                .size(dp(28.))
                .into_any_element(),
            None => div().into_any_element(),
        }
    }

    /// Every strategy note, with its game.
    pub(in crate::app) fn strategy_notes(
        &self,
    ) -> impl Iterator<Item = (Title, &veyveytool_notes::Note)> {
        let titles = |note: &veyveytool_notes::Note| {
            (Title::ALL.into_iter()).find(|title| title.short() == note.game)
        };
        let notes = self.inspector.notes.book.notes.iter();
        notes.filter_map(move |note| Some((titles(note)?, note)))
    }

    /// Goes to a strategy note, on its boss.
    pub(in crate::app) fn open_strategy(
        &mut self,
        title: Title,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let boss = (self.inspector.notes.book.get(id)).and_then(veyveytool_notes::Note::boss);
        self.show_page(title, window, cx);
        if let Some(boss) = boss
            && self
                .current(title)
                .is_none_or(|data| data.enemy.chr != boss)
        {
            self.select_model(title, boss, cx);
        }
        self.inspector.notes.open = Some(id);
        // The pane is small beside the fight.
        let context = self.context();
        let pane =
            veyveytool_core::custom::Slot::pane(context, Pane::Inspector(InspectorPane::Notes));
        let notes = (panes::Scope::Feature(context), pane);
        self.action(Action::ZoomPane(Some(notes)), window, cx);
    }

    /// Follow a `[[...]]` link: attacks open their timeline, media open.
    pub(in crate::app) fn open_reference(
        &mut self,
        title: Title,
        id: u64,
        inner: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let note = self.inspector.notes.book.get(id);
        let boss = note.and_then(veyveytool_notes::Note::boss);
        let Some(reference) = veyveytool_notes::references(&format!("[[{inner}]]")).pop() else {
            return;
        };
        let is_media = matches!(
            reference.kind,
            ReferenceKind::Image { .. } | ReferenceKind::Video { .. }
        );
        // A strat can be read on Boss stats, whatever boss was chosen here.
        let is_elsewhere = !is_media
            && (self.workspaces.open.is_some()
                || self.context().section != Section::Inspector
                || note.is_none());
        if is_elsewhere {
            self.show_page(title, window, cx);
        }
        match reference.kind {
            ReferenceKind::Attack { chr, animation } => {
                self.action(Action::ZoomPane(None), window, cx);
                self.inspector.live = false;
                let chr = chr.or(boss);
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
            .border_color(DIVIDER.rgb())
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
            .child(self.note_file_buttons(
                "boss",
                Some(veyveytool_note_files::Selection::Boss(
                    title.short().into(),
                    chr,
                )),
                cx,
            ));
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

fn about_note(title: Title, id: u64) -> About {
    About {
        key: NoteKey::Strategy(title, id),
        games: game_of(title).map(Into::into).into_iter().collect(),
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
        .border_color(rgb(if about_selected {
            ATTACK.get()
        } else {
            DIVIDER.get()
        }))
        .cursor_pointer()
        .hover(|s| s.bg(HOVER.rgb()))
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

/// Keep the caption and thumbnail key after the encounter leaves the small
/// back-navigation cache. A page may mention many different enemies.
#[derive(Clone)]
struct Attack {
    name: String,
    detail: String,
    #[cfg(feature = "viewer3d")]
    key: veyveytool_thumbnails::Key,
}

impl Desktop {
    pub(in crate::app) fn reference_scope(&self, about: &About) -> Option<(Title, u64)> {
        if let NoteKey::Strategy(title, id) = about.key {
            return Some((title, id));
        }
        let game = about
            .games
            .first()
            .map_or(self.context().game, |g| g.backend());
        Some((
            self.inspector_title(FeatureContext {
                game,
                ..self.context()
            })?,
            0,
        ))
    }

    pub(in crate::app) fn reference_card(
        &mut self,
        about: &About,
        reference: &veyveytool_notes::Reference,
        large: bool,
        cx: &mut Context<Self>,
    ) -> Option<crate::app::notes::Card> {
        use crate::app::notes::Card;
        if self.inspector.notes.generation != self.inspector.generation {
            self.inspector.notes.generation = self.inspector.generation;
            self.inspector.notes.attacks.clear();
        }
        let (title, id) = self.reference_scope(about)?;
        let note = self.inspector.notes.book.get(id);
        let mut card = Card {
            name: reference.label(),
            ..Default::default()
        };
        match reference.kind {
            ReferenceKind::Attack { chr, animation } => {
                let chr = chr
                    .or_else(|| note?.boss())
                    .or_else(|| self.current(title).map(|d| d.enemy.chr))?;
                let animation = u64::from(animation);
                card.kind = "attack";
                let key = (title, chr, animation);
                let current = self.current(title).filter(|d| d.enemy.chr == chr);
                let Some(Load::Ready(catalog)) = self.inspector.enemies.catalogs.get(&title) else {
                    if self.inspector_catalog_error(title).is_some() {
                        return None;
                    }
                    self.ensure_catalog(title, cx);
                    return Some(card);
                };
                let enemy = current
                    .as_ref()
                    .map(|d| d.enemy.id)
                    .or_else(|| catalog.enemy(chr).map(|e| e.id))?;
                let ready = self.inspector.enemies.data.get(&(title, enemy));
                let attack = if let Some(Load::Ready(data)) = ready {
                    let exists = data.blows.contains_key(&animation)
                        || data
                            .tae
                            .iter()
                            .flat_map(|t| &t.animations)
                            .any(|a| a.id == animation)
                        || data.attacks().contains_key(&(animation as u32));
                    let attack = exists.then(|| Attack {
                        name: self
                            .attack_name(title, data, animation)
                            .unwrap_or_else(|| format!("Attack {animation}")),
                        detail: data
                            .blows
                            .get(&animation)
                            .and_then(|b| b.first())
                            .map(|hit| format!("hits after {:.1} s", hit.at))
                            .unwrap_or_default(),
                        #[cfg(feature = "viewer3d")]
                        key: veyveytool_thumbnails::Key::new(
                            catalog,
                            data,
                            animation,
                            veyveytool_thumbnails::representative(data, animation),
                        ),
                    });
                    if self.inspector.notes.attacks.len() >= 512 {
                        self.inspector.notes.attacks.clear();
                    }
                    self.inspector.notes.attacks.insert(key, attack.clone());
                    attack?
                } else if let Some(known) = self.inspector.notes.attacks.get(&key) {
                    known.clone()?
                } else {
                    if matches!(ready, Some(Load::Failed(_))) {
                        return None;
                    }
                    let desktop = cx.weak_entity();
                    card.picture = Some(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, cx| {
                                if !bounds.intersects(&window.content_mask().bounds) {
                                    return;
                                }
                                let _ = desktop.update(cx, |this, cx| {
                                    let loads = this
                                        .inspector
                                        .enemies
                                        .data
                                        .values()
                                        .filter(|v| matches!(v, Load::Loading))
                                        .count();
                                    if loads < 2 {
                                        this.ensure_enemy(title, enemy, cx);
                                    }
                                });
                            },
                        )
                        .size_full()
                        .into_any_element(),
                    );
                    return Some(card);
                };
                card.name = attack.name;
                card.detail = attack.detail;
                #[cfg(feature = "viewer3d")]
                {
                    let catalog = catalog.clone();
                    self.ensure_thumbnails(cx);
                    card.picture = Some(
                        self.portrait_of(&catalog, attack.key)
                            .size_full()
                            .into_any_element(),
                    );
                }
            }
            ReferenceKind::Video { index, at } => {
                let Media::Video {
                    source,
                    start,
                    caption,
                } = note?.media.get(index.checked_sub(1)?)?
                else {
                    return None;
                };
                if source.starts_with("missing:") || source.is_empty() {
                    return None;
                }
                card.name = if caption.is_empty() {
                    source.rsplit(['/', '\\']).next()?.to_owned()
                } else {
                    caption.clone()
                };
                card.kind = "video";
                card.detail = veyveytool_notes::timestamp(at.unwrap_or(*start));
                if large {
                    card.picture = Some(
                        row()
                            .size_full()
                            .justify_center()
                            .child(icon("play").size(dp(32.)).text_color(rgb(0xffffff)))
                            .into_any_element(),
                    );
                }
            }
            ReferenceKind::Image { index } => {
                let Media::Image { path, caption } = note?.media.get(index.checked_sub(1)?)? else {
                    return None;
                };
                if veyveytool_notes::missing_image(path).is_some() {
                    return None;
                }
                card.kind = "image";
                if !caption.is_empty() {
                    card.name = caption.clone();
                }
                if large {
                    card.picture = Some(self.note_picture(path));
                }
            }
            ReferenceKind::Act { battle_id, act } => {
                let data = self.current(title)?;
                let script = data.scripts.iter().find(|s| s.battle_id == battle_id)?;
                if !script.acts.iter().any(|a| a.number == act) {
                    return None;
                }
                card.kind = "act";
                if let Some(game) = game_of(title)
                    && let Some(name) =
                        self.act_name(game, &self.act_key(game, &data, battle_id), act)
                {
                    card.name = name.into();
                }
            }
            ReferenceKind::Boss { chr } => {
                card.kind = "boss";
                card.name = title.character_name(chr)?.to_owned();
            }
        }
        Some(card)
    }
}
