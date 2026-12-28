//! Finding a note by its name, or by any line in it, with the note beside
//! the list.
use super::*;
use std::ops::Range;
use veyveytool_core::{custom::game_label, maps::library};
use veyveytool_grep::{Line, find};

/// How many lines a search lists.
const MOST: usize = 500;
/// How many lines are shown before the one that was found.
const BEFORE: usize = 8;
/// How long the way to a note may take, with a boss to load.
const JUMP: std::time::Duration = std::time::Duration::from_secs(20);

/// Any note of the app.
pub(in crate::app) struct Found {
    key: NoteKey,
    title: String,
    detail: String,
    game: Option<Game>,
    text: String,
}

/// The palette as it looks for notes.
pub(in crate::app) struct NoteSearch {
    notes: Vec<Found>,
    /// It looks in the text, not at the names.
    pub(in crate::app) in_text: bool,
    lines: Vec<Line>,
}

/// Where to go in a note that is being opened.
pub(super) struct Jump {
    note: NoteKey,
    place: Range<usize>,
    since: Instant,
}

/// The games a query is about, `@er` or so, and what's left of it.
fn narrowed(query: &str) -> (Option<&str>, &str) {
    let query = query.trim_start();
    match query.strip_prefix('@') {
        Some(rest) => {
            let (game, rest) = rest.split_once(' ').unwrap_or((rest, ""));
            (Some(game).filter(|game| !game.is_empty()), rest)
        }
        None => (None, query),
    }
}

/// `line` from a bit before the first of `marks`, with those moved along.
fn around(line: &str, marks: &[Range<usize>]) -> (String, Vec<Range<usize>>) {
    const LEAD: usize = 24;
    let from = line.len() - line.trim_start().len();
    let first = marks.first().map_or(from, |mark| mark.start);
    let mut start = from;
    if first > from + LEAD * 2 {
        start = first - LEAD;
        while !line.is_char_boundary(start) {
            start -= 1;
        }
    }
    let sign = if start > from { "…" } else { "" };
    let moved = |at: usize| at.max(start) - start + sign.len();
    let marks = marks.iter().filter(|mark| mark.end > start);
    let marks = marks
        .map(|mark| moved(mark.start)..moved(mark.end))
        .collect();
    (format!("{sign}{}", &line[start..]), marks)
}

impl NoteSearch {
    /// The rows for `query`, when it looks in the text.
    fn rows(&mut self, query: &str) -> Vec<PickItem> {
        let (game, query) = narrowed(query);
        let is_in = |note: &Found| match (game, note.game) {
            (None, _) => true,
            (Some(game), Some(own)) => {
                search::label_filter(game)(&format!("{} {own}", game_label(own)).to_lowercase())
            }
            (Some(_), None) => false,
        };
        let texts = self
            .notes
            .iter()
            .map(|note| if is_in(note) { &*note.text } else { "" });
        self.lines = find(texts, query, MOST);
        let row = |line: &Line| {
            let note = &self.notes[line.text];
            let place =
                line.range.start + line.marks[0].start..line.range.start + line.marks[0].end;
            PickItem {
                title: around(&note.text[line.range.clone()], &line.marks).0,
                detail: format!("{}:{} · {}", note.title, line.number, note.detail),
                action: Action::OpenNote(note.key.clone(), Some(place)),
                game: note.game,
            }
        };
        self.lines.iter().map(row).collect()
    }

    /// What's marked in the title of a row, when it looks in the text.
    pub(in crate::app) fn marks(&self, row: usize) -> Option<Vec<Range<usize>>> {
        let line = self.lines.get(row).filter(|_| self.in_text)?;
        let text = &self.notes[line.text].text[line.range.clone()];
        Some(around(text, &line.marks).1)
    }
}

impl Desktop {
    /// Every note there is, of every kind.
    fn every_note(&self) -> Vec<Found> {
        let mut found = Vec::new();
        #[cfg(feature = "inspector")]
        found.extend(self.strategy_notes().map(|(title, note)| {
            let game = inspector::game_of(title);
            let boss = note.boss().and_then(|boss| title.character_name(boss));
            let label = title.short().to_uppercase();
            Found {
                key: NoteKey::Strategy(title, note.id),
                title: note.title.clone(),
                detail: match boss {
                    Some(boss) => format!("{boss} · {label}"),
                    None => format!("strategy · {label}"),
                },
                game,
                text: note.body.clone(),
            }
        }));
        let workspaces = self.workspaces.store.entries.iter();
        found.extend(workspaces.map(|workspace| Found {
            key: NoteKey::Workspace(workspace.id),
            title: workspace.name.clone(),
            detail: "workspace".into(),
            game: workspace.game(),
            text: workspace.notes.clone(),
        }));
        for instance in &self.maps.instances.entries {
            let pack = library::pack(instance.game).ok();
            let game = instance.game.backend();
            found.extend(instance.notes.iter().map(|note| {
                let place = pack.and_then(|pack| {
                    let mut places = pack.places.iter();
                    places.find(|place| pack.annotation_target(place) == note.target)
                });
                Found {
                    key: NoteKey::Place(instance.game, instance.id, note.target.clone()),
                    title: match place {
                        Some(place) => place.name.clone(),
                        None if note.label.is_empty() => "Somewhere".into(),
                        None => note.label.clone(),
                    },
                    detail: format!("map · {} · {}", instance.name, game_label(game)),
                    game: Some(game),
                    text: note.note.clone(),
                }
            }));
        }
        for run in &self.saves.runs.entries {
            let splits = run.splits.iter().enumerate();
            found.extend(splits.map(|(at, split)| {
                let id = run.game_of(at);
                let mut games = veyveytool_core::custom::GAMES.into_iter();
                Found {
                    key: NoteKey::Split {
                        run: run.key.clone(),
                        split: split.key.clone(),
                    },
                    title: split.name.clone(),
                    detail: format!("split · {}", run.name),
                    game: games.find(|game| veyveytool_core::route::game_id(*game) == id),
                    text: split.note.clone(),
                }
            }));
        }
        found.extend(self.saves.every_note().iter().map(|noted| Found {
            key: NoteKey::Save(noted.entry),
            title: noted.name.clone(),
            detail: format!("save · {}", noted.game),
            game: None,
            text: noted.text.clone(),
        }));
        // Workspaces and strategy notes are notes with nothing in them too.
        found.retain(|note| match note.key {
            NoteKey::Place(..) | NoteKey::Split { .. } | NoteKey::Workspace(_) => {
                !note.text.trim().is_empty()
            }
            _ => true,
        });
        found
    }

    /// What a note is called, if it's still there.
    pub(in crate::app) fn note_title(&self, key: &NoteKey) -> Option<String> {
        match key {
            NoteKey::Workspace(id) => Some(self.workspaces.store.get(*id)?.name.clone()),
            #[cfg(feature = "inspector")]
            NoteKey::Strategy(title, id) => {
                let mut notes = self.strategy_notes();
                let found = notes.find(|(own, note)| own == title && note.id == *id);
                found.map(|(_, note)| note.title.clone())
            }
            NoteKey::Place(edition, notes, target) => {
                let mut maps = self.maps.instances.entries.iter();
                let map = maps.find(|map| map.game == *edition && map.id == *notes)?;
                let note = map.notes.iter().find(|note| note.target == *target)?;
                let pack = library::pack(*edition).ok();
                let place = pack.and_then(|pack| {
                    let mut places = pack.places.iter();
                    places.find(|place| pack.annotation_target(place) == *target)
                });
                Some(match place {
                    Some(place) => place.name.clone(),
                    None if note.label.is_empty() => "Somewhere".into(),
                    None => note.label.clone(),
                })
            }
            NoteKey::Save(entry) => {
                let mut notes = self.saves.every_note().iter();
                Some(notes.find(|note| note.entry == *entry)?.name.clone())
            }
            NoteKey::Split { run, split } => {
                Some(self.saves.runs.get(run)?.split(split)?.name.clone())
            }
        }
    }

    /// Opens the palette for notes, by their names or by what's in them.
    pub(in crate::app) fn find_note(
        &mut self,
        in_text: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "inspector")]
        self.ensure_notes(cx);
        // Switching keeps what was typed.
        let query = (self.ui.palette.as_ref())
            .filter(|palette| palette.notes.is_some())
            .map(|palette| palette.query.clone());
        let placeholder = if in_text {
            "Search in every note…"
        } else {
            "Find a note…"
        };
        self.open_picker(Vec::new(), placeholder, window, cx);
        let notes = self.every_note();
        if let Some(palette) = &mut self.ui.palette {
            palette.notes = Some(NoteSearch {
                notes,
                in_text,
                lines: Vec::new(),
            });
        }
        self.search_notes(query.unwrap_or_default());
        cx.notify();
    }

    /// Whether the palette looks for notes, and in their text.
    pub(in crate::app) fn finds_notes(&self) -> Option<bool> {
        Some(self.ui.palette.as_ref()?.notes.as_ref()?.in_text)
    }

    /// Reads the notes again, once those of the bosses are loaded.
    #[cfg(feature = "inspector")]
    pub(in crate::app) fn reload_note_search(&mut self) {
        let notes = self.every_note();
        let Some(palette) = &mut self.ui.palette else {
            return;
        };
        if let Some(search) = &mut palette.notes {
            search.notes = notes;
            palette.items.clear();
            let query = palette.query.clone();
            self.search_notes(query);
        }
    }

    pub(in crate::app) fn search_notes(&mut self, query: String) {
        let Some(palette) = &mut self.ui.palette else {
            return;
        };
        palette.query = query;
        palette.selected = 0;
        let Some(search) = &mut palette.notes else {
            return;
        };
        if search.in_text {
            let rows = search.rows(&palette.query);
            palette.show_items(rows);
        } else {
            if palette.items.is_empty() {
                palette.finder = None;
                palette.items = (search.notes.iter())
                    .map(|note| PickItem {
                        title: note.title.clone(),
                        detail: note.detail.clone(),
                        action: Action::OpenNote(note.key.clone(), None),
                        game: note.game,
                    })
                    .collect();
            }
            palette.pick();
        }
        self.show_picked(ScrollStrategy::Top);
    }

    /// The chosen note, from around the line that was found.
    pub(in crate::app) fn note_preview(&self) -> Option<AnyElement> {
        let palette = self.ui.palette.as_ref()?;
        let search = palette.notes.as_ref()?;
        let row = *palette.picked.get(palette.selected)?;
        let line = search.lines.get(row).filter(|_| search.in_text);
        let note = search.notes.get(line.map_or(row, |line| line.text))?;
        let accent = ACCENT.get();
        let first = line.map_or(0, |line| line.number.saturating_sub(1 + BEFORE));
        let digits = (note.text.lines().count().max(1).ilog10() + 1) as f32;
        let lines = note.text.lines().enumerate().skip(first).take(60);
        let lines = lines.map(|(index, text)| {
            let is_it = line.is_some_and(|line| line.number == index + 1);
            let marks = line.filter(|_| is_it).map(|line| line.marks.clone());
            row_of_text(
                index + 1,
                digits,
                text,
                marks.unwrap_or_default(),
                is_it,
                accent,
            )
        });
        Some(
            column()
                .size_full()
                .child(
                    super::super::row()
                        .px_3()
                        .pb_2()
                        .gap_2()
                        .child(label(note.title.clone()).truncate())
                        .child(muted(note.detail.clone()).truncate().text_size(dp(12.))),
                )
                .child(
                    column()
                        .flex_1()
                        .overflow_hidden()
                        .text_size(dp(13.))
                        .line_height(dp(19.))
                        .when(note.text.trim().is_empty(), |body| {
                            body.child(muted("Nothing written yet").px_3())
                        })
                        .children(lines),
                )
                .into_any_element(),
        )
    }

    /// Opens a note, at this place in its text if there's one.
    pub(in crate::app) fn open_note_at(
        &mut self,
        note: NoteKey,
        place: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(place) = place {
            if !self.persistence.note_mode.editor() {
                self.persistence.note_mode = saver::NoteMode::Live;
            }
            self.notes.jump = Some(Jump {
                note: note.clone(),
                place,
                since: Instant::now(),
            });
        }
        self.go_to_note(note, window, cx);
    }

    /// Goes to the place that was asked for, once its note is shown.
    pub(super) fn arrive(
        &mut self,
        state: &Entity<TextareaState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(jump) = &self.notes.jump else {
            return;
        };
        if jump.since.elapsed() > JUMP {
            self.notes.jump = None;
            return;
        }
        let about = self.notes.about(state.entity_id());
        if about.is_none_or(|about| about.key != jump.note) {
            return;
        }
        let place = jump.place.clone();
        self.notes.jump = None;
        state.update(cx, |state, cx| {
            if state.value().get(place.clone()).is_some() {
                state.set_selected_range(place.start..place.start, cx);
            }
            state.focus(window, cx);
        });
        // The box has no lines to scroll to before it was drawn.
        let state = state.downgrade();
        cx.on_next_frame(window, move |_, window, cx| {
            cx.on_next_frame(window, move |_, _, cx| {
                if let Some(state) = state.upgrade() {
                    scroll(&state, Scroll::Center, cx);
                }
            });
        });
    }
}

fn row_of_text(
    number: usize,
    digits: f32,
    text: &str,
    marks: Vec<Range<usize>>,
    is_it: bool,
    accent: u32,
) -> Div {
    super::super::row()
        .items_start()
        .flex_shrink_0()
        .px_3()
        .gap_3()
        .when(is_it, |line| line.bg(rgba(accent << 8 | 0x20)))
        .child(
            div()
                .flex_shrink_0()
                .w(dp(digits * 8.))
                .text_right()
                .text_color(rgb(if is_it { accent } else { MUTED.get() }))
                .child(number.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(views::marked(text.to_owned(), marks, accent)),
        )
}

#[cfg(test)]
mod tests {
    use super::{around, narrowed};

    #[test]
    fn a_long_line_starts_near_what_was_found() {
        let (text, marks) = around("  roll left", std::slice::from_ref(&(2..6)));
        assert_eq!((&*text, &text[marks[0].clone()]), ("roll left", "roll"));
        let long = format!("{} then roll left", "ü".repeat(80));
        let at = long.find("roll").unwrap();
        let (text, marks) = around(&long, std::slice::from_ref(&(at..at + 4)));
        assert!(text.starts_with('…') && text.len() < 60, "{text}");
        assert_eq!(&text[marks[0].clone()], "roll");
    }

    #[test]
    fn a_game_can_come_first() {
        assert_eq!(narrowed("@er roll left"), (Some("er"), "roll left"));
        assert_eq!(narrowed("@er"), (Some("er"), ""));
        assert_eq!(narrowed("roll @er"), (None, "roll @er"));
        assert_eq!(narrowed("@"), (None, ""));
    }
}
