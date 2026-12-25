//! Suggestions while a link is typed: `[[` or `@` lists what there is to link
//! to, narrowed by what follows.
use super::links::glyph;
use super::*;
use veyveytool_core::maps::links as places;
use veyveytool_fuzzy::Finder;

/// How many are shown at once.
const SHOWN: usize = 8;
const ROW: f32 = 32.;
const WIDTH: f32 = 340.;

/// Something to link to.
pub(in crate::app) struct Suggestion {
    pub(in crate::app) name: String,
    pub(in crate::app) detail: String,
    /// What goes in the brackets.
    pub(in crate::app) link: String,
    pub(in crate::app) picture: Picture,
}

pub(in crate::app) enum Picture {
    Icon(String),
    /// An attack of the boss that's chosen in this game.
    #[cfg(feature = "inspector")]
    Attack(veyveytool_inspector::Title, u64),
}

/// The open list.
pub(super) struct Suggest {
    editor: EntityId,
    /// What a chosen link takes the place of.
    typed: Range<usize>,
    query: String,
    all: Vec<Suggestion>,
    finder: Finder,
    found: Vec<usize>,
    chosen: usize,
    /// The first one that's shown.
    top: usize,
}

impl Suggest {
    fn search(&mut self, query: &str) {
        // `attack:3000` is what's written, "attack 3000" what's listed.
        // Margit is more often meant than Margit's Shackle.
        let is_item = |row: usize| u8::from(self.all[row].detail.starts_with("item"));
        self.found = (self.finder).search_ranked(&query.replace(':', " "), is_item);
        self.query = query.to_owned();
        self.choose(0);
    }

    fn choose(&mut self, row: usize) {
        self.chosen = row.min(self.found.len().saturating_sub(1));
        let first = (self.chosen + 1).saturating_sub(SHOWN);
        self.top = self.top.clamp(first, self.chosen);
    }

    fn step(&mut self, by: isize) {
        let rows = self.found.len().max(1) as isize;
        self.choose((self.chosen as isize + by).rem_euclid(rows) as usize);
    }
}

/// The link that's being written up to `cursor`: from where, and what of it.
fn started(text: &str, cursor: usize) -> Option<(usize, &str)> {
    let line = line_of(text, cursor).start;
    let before = &text[line..cursor];
    if let Some(open) = before.rfind("[[")
        && !before[open..].contains("]]")
    {
        return Some((line + open, before[open + 2..].trim_start()));
    }
    let at = before.rfind('@')?;
    let (left, query) = (&before[..at], &before[at + 1..]);
    // Not in an address, or a time like `video:1@1:23`.
    let is_free = !left.ends_with(|c: char| c.is_alphanumeric());
    (is_free && !query.contains(char::is_whitespace)).then_some((line + at, query))
}

impl Desktop {
    /// Everything a note can link to, what's closest to it first.
    fn suggestions(&mut self, about: &About, cx: &mut Context<Self>) -> Vec<Suggestion> {
        let mut found = Vec::new();
        #[cfg(feature = "inspector")]
        {
            self.ensure_notes(cx);
            if let NoteKey::Strategy(title, note) = about.key {
                #[cfg(feature = "viewer3d")]
                self.ensure_thumbnails(cx);
                found = self.reference_suggestions(title, note);
            }
        }
        #[cfg(not(feature = "inspector"))]
        let _ = cx;
        found.extend(self.named_things().into_iter().map(|thing| Suggestion {
            link: format!("{}:{}", thing.kind, thing.name),
            picture: Picture::Icon(format!("material/{}", glyph(thing.kind))),
            name: thing.name,
            detail: thing.detail,
        }));
        let has_games = about.games.len() > 1;
        found.extend((places::catalog(&about.games).into_iter()).map(|target| {
            let game = veyveytool_core::custom::game_label(target.game());
            let kind = match &target {
                places::Target::Place { kind, .. } => kind.as_str(),
                places::Target::Item { .. } => "item",
            };
            let (link, detail) = if has_games {
                (
                    format!("{game}: {}", target.name()),
                    format!("{kind} · {game}"),
                )
            } else {
                (target.name().to_owned(), kind.to_owned())
            };
            Suggestion {
                link,
                detail,
                picture: Picture::Icon(format!("map-icons/{}.svg", map::icon_name(target.icon()))),
                name: target.name().to_owned(),
            }
        }));
        found
    }

    /// Opens, narrows or closes the list for what's written at the cursor.
    pub(super) fn update_suggest(
        &mut self,
        state: &Entity<TextareaState>,
        is_focused: bool,
        cx: &mut Context<Self>,
    ) {
        let id = state.entity_id();
        let is_here = (self.notes.suggest.as_ref()).is_some_and(|open| open.editor == id);
        let Some(editor) = self.notes.editors.get(&id) else {
            return;
        };
        let (text, cursor) = {
            let state = state.read(cx);
            (state.value(), state.cursor())
        };
        // Going through a note doesn't open it, only writing does.
        let is_written = is_focused && editor.written == Some(cursor);
        let link =
            started(&text, cursor).filter(|(start, _)| is_written && editor.closed != Some(*start));
        let Some((start, query)) = link else {
            if is_here {
                self.notes.suggest = None;
            }
            return;
        };
        let is_same =
            (self.notes.suggest.as_ref()).is_some_and(|open| is_here && open.typed.start == start);
        if !is_same {
            let about = editor.about.clone();
            let all = self.suggestions(&about, cx);
            let mut finder = Finder::default();
            finder.set_rows(all.iter().map(|row| (&row.name, &row.detail)));
            self.notes.suggest = Some(Suggest {
                editor: id,
                typed: start..cursor,
                query: String::new(),
                found: (0..all.len()).collect(),
                all,
                finder,
                chosen: 0,
                top: 0,
            });
        }
        if let Some(open) = &mut self.notes.suggest {
            open.typed.end = cursor;
            if open.query != query {
                open.search(query);
            }
        }
    }

    /// Whether the key was one for the open list.
    pub(super) fn suggest_key(
        &mut self,
        keystroke: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let held = keystroke.modifiers;
        let Some(open) = &mut self.notes.suggest else {
            return false;
        };
        if held.alt || held.platform || open.found.is_empty() {
            return false;
        }
        match (&*keystroke.key, held.control) {
            ("down", false) | ("n", true) => open.step(1),
            ("up", false) | ("p", true) => open.step(-1),
            ("tab", false) if held.shift => open.step(-1),
            ("tab", false) | ("enter", false) | ("y", true) => {
                self.accept_suggestion(None, window, cx)
            }
            ("escape", false) => {
                let start = open.typed.start;
                if let Some(editor) = self.notes.editors.get_mut(&open.editor) {
                    editor.closed = Some(start);
                }
                self.notes.suggest = None;
                cx.notify();
                // Vim leaves insert mode with the same press.
                return !self.notes.settings.vim;
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    /// Writes the chosen link, or the one in this row.
    fn accept_suggestion(
        &mut self,
        row: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.notes.suggest.take() else {
            return;
        };
        let Some(chosen) = open.found.get(row.unwrap_or(open.chosen)) else {
            return;
        };
        let state =
            (self.notes.editors.get(&open.editor)).and_then(|editor| editor.state.upgrade());
        let Some(state) = state else {
            return;
        };
        let link = format!("[[{}]]", open.all[*chosen].link);
        state.update(cx, |state, cx| {
            let text = state.value();
            let Range { start, mut end } = open.typed;
            if text.get(start..end).is_none() {
                return;
            }
            // The brackets may be closed already.
            if text[end..].starts_with("]]") {
                end += 2;
            }
            let _ = state.set_tokens(InputContent::new(text), cx);
            state.set_selected_range(start..end, cx);
            state.replace(link, window, cx);
        });
        cx.notify();
    }

    /// The list, below the link that's being written.
    pub(super) fn suggest_list(
        &mut self,
        state: &Entity<TextareaState>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let accent = self.ui.appearance.accent();
        let open = self.notes.suggest.as_mut()?;
        if open.editor != state.entity_id() || open.found.is_empty() {
            return None;
        }
        let start = open.typed.start;
        let at = state.read(cx).range_to_bounds(&(start..start))?;
        let rows = open.found.len().min(open.top + SHOWN);
        let shown: Vec<_> = (open.top..rows)
            .map(|row| {
                let index = open.found[row];
                let Suggestion { name, detail, .. } = &open.all[index];
                let (in_name, in_detail) = open.finder.marks(name, detail);
                let texts = (
                    views::marked(name.clone(), in_name, accent),
                    views::marked(detail.clone(), in_detail, accent),
                );
                (row, index, row == open.chosen, texts)
            })
            .collect();
        let open = self.notes.suggest.as_ref()?;
        let rows = shown
            .into_iter()
            .map(|(row, index, is_chosen, (name, detail))| {
                let picture = match &open.all[index].picture {
                    Picture::Icon(path) => gpui::component::Icon::default()
                        .path(path.clone())
                        .size(dp(16.))
                        .text_color(rgb(MUTED))
                        .into_any_element(),
                    #[cfg(feature = "inspector")]
                    Picture::Attack(title, animation) => {
                        self.suggestion_picture(*title, *animation)
                    }
                };
                super::super::row()
                    .id(("suggestion", row))
                    .h(dp(ROW))
                    .px_2()
                    .gap_2()
                    .rounded_sm()
                    .cursor_pointer()
                    .when(is_chosen, |line| line.bg(rgba(accent << 8 | 0x30)))
                    .when(!is_chosen, |line| {
                        line.hover(|line| line.bg(rgb(POPUP_HOVER)))
                    })
                    .child(
                        super::super::row()
                            .size(dp(28.))
                            .flex_shrink_0()
                            .justify_center()
                            .child(picture),
                    )
                    .child(div().min_w_0().truncate().child(name))
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex_shrink_0()
                            .max_w(dp(150.))
                            .truncate()
                            .text_size(dp(11.))
                            .text_color(rgb(MUTED))
                            .child(detail),
                    )
                    // The note keeps the focus.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.accept_suggestion(Some(row), window, cx);
                        }),
                    )
            });
        let list = column()
            .w(dp(WIDTH))
            .p_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(BORDER_STRONG))
            .bg(rgb(POPUP))
            .shadow_lg()
            .text_size(dp(13.))
            .text_color(rgb(TEXT))
            .occlude()
            .on_scroll(cx.listener(|this, event: &gpui::ScrollEvent, _, cx| {
                let up = event.delta.pixel_delta(px(1.)).y > px(0.);
                if let Some(open) = &mut this.notes.suggest {
                    let next = if up {
                        open.chosen.saturating_sub(1)
                    } else {
                        open.chosen + 1
                    };
                    open.choose(next);
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .children(rows);
        let place = gpui::anchored()
            .position(at.bottom_left() + point(px(0.), dp(4.)))
            .snap_to_window_with_margin(px(8.))
            .child(list);
        Some(gpui::deferred(place).with_priority(2).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{Suggest, started};

    #[test]
    fn a_link_starts_with_brackets_or_an_at() {
        let at_end = |text| started(text, str::len(text));
        assert_eq!(at_end("go to [["), Some((6, "")));
        assert_eq!(at_end("one\ngo to [[red wolf"), Some((10, "red wolf")));
        assert_eq!(at_end("[[Margit]] and"), None);
        assert_eq!(at_end("[[Margit]] and @go"), Some((15, "go")));
        assert_eq!(at_end("@"), Some((0, "")));
        assert_eq!(at_end("(@mar"), Some((1, "mar")));
        assert_eq!(at_end("me@home"), None);
        assert_eq!(at_end("at @ home"), None);
        assert_eq!(at_end("[[video:1@1:2"), Some((0, "video:1@1:2")));
        assert_eq!(started("[[Mar\nx", 7), None);
    }

    #[test]
    fn the_list_goes_around_and_scrolls() {
        let mut list = Suggest {
            editor: super::gpui::EntityId::from(1),
            typed: 0..2,
            query: String::new(),
            all: Vec::new(),
            finder: super::Finder::default(),
            found: (0..20).collect(),
            chosen: 0,
            top: 0,
        };
        list.step(-1);
        assert_eq!((list.chosen, list.top), (19, 12));
        list.step(1);
        assert_eq!((list.chosen, list.top), (0, 0));
        for _ in 0..8 {
            list.step(1);
        }
        assert_eq!((list.chosen, list.top), (8, 1));
    }
}
