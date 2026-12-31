//! What a note can link to: everything of the app by its name, and in a
//! strategy note the attacks of its boss.
use super::super::*;
use gpui::base::input::InlineToken;
use gpui::component::input::TextareaState;
use std::ops::Range;
use veyveytool_core::maps::{AnnotationTarget, GameEdition, links};
#[cfg(feature = "inspector")]
use veyveytool_inspector::Title;
use veyveytool_saves::EntryId;

/// Which note it is.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) enum NoteKey {
    Workspace(u64),
    #[cfg(feature = "inspector")]
    Strategy(Title, u64),
    /// On the map, in the notes with this number.
    Place(GameEdition, u64, AnnotationTarget),
    Save(EntryId),
    Split {
        run: String,
        split: String,
    },
}

/// The note in a text box, and the games its links look in.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct About {
    pub(in crate::app) key: NoteKey,
    pub(in crate::app) games: Vec<GameEdition>,
}

impl About {
    pub(in crate::app) fn place(game: GameEdition, notes: u64, place: AnnotationTarget) -> Self {
        Self {
            key: NoteKey::Place(game, notes, place),
            games: vec![game],
        }
    }
}

/// A link in a note: where, what to open, and the name to show.
pub(super) struct NoteLink {
    pub(super) range: Range<usize>,
    pub(super) id: String,
    pub(super) name: String,
}

/// What can be linked with its kind before the name: `[[save:Margit/start]]`.
const KINDS: [&str; 4] = ["note", "workspace", "run", "save"];

/// The kind and the name of a link to something of the app.
pub(super) fn named(inner: &str) -> Option<(&'static str, &str)> {
    let (kind, name) = inner.split_once(':')?;
    let kind = KINDS.into_iter().find(|known| *known == kind.trim())?;
    Some((kind, name.trim()))
}

/// Something of the app that a note can link to.
pub(super) struct Named {
    pub(super) kind: &'static str,
    pub(super) name: String,
    /// What tells it from others with a similar name.
    pub(super) detail: String,
    pub(super) action: Action,
}

fn icon_of(id: &str) -> String {
    let kind = id.split('|').nth(1).unwrap_or_default();
    match id.split('|').next() {
        Some("app") => format!("material/{}", glyph(kind)),
        Some("video") => "material/videocam".into(),
        Some("ref") => "material/target".into(),
        _ => format!("map-icons/{}.svg", map::link_icon(id)),
    }
}

pub(super) fn glyph(kind: &str) -> &'static str {
    match kind {
        "save" => "saves",
        "run" => "hits",
        "note" => "edit",
        _ => "dashboard",
    }
}

impl Desktop {
    /// The app's own things that notes can link to.
    pub(super) fn named_things(&self) -> Vec<Named> {
        let mut found = Vec::new();
        #[cfg(feature = "inspector")]
        found.extend(self.strategy_notes().map(|(title, note)| Named {
            kind: "note",
            name: note.title.clone(),
            detail: format!("note · {}", title.short().to_uppercase()),
            action: Action::OpenNote(NoteKey::Strategy(title, note.id), None),
        }));
        found.extend(self.workspaces.store.entries.iter().map(|workspace| Named {
            kind: "workspace",
            name: workspace.name.clone(),
            detail: "workspace".into(),
            action: Action::OpenCustom(workspace.id),
        }));
        found.extend(self.saves.runs.entries.iter().map(|run| Named {
            kind: "run",
            name: run.name.clone(),
            detail: "run".into(),
            action: Action::OpenRun(run.key.clone()),
        }));
        found.extend(self.saves.every_save().map(|(entry, path, profile)| Named {
            kind: "save",
            name: path.clone(),
            detail: format!("save · {profile}"),
            action: Action::Saves(saves::SavesAction::Reveal(*entry)),
        }));
        // What's in brackets can't have any itself.
        found.retain(|thing| {
            !thing.name.trim().is_empty() && !thing.name.contains(['[', ']', '\n'])
        });
        found
    }

    /// Changes with what there is to link to, which loads after the notes.
    pub(super) fn linkable(&self) -> [usize; 5] {
        #[cfg(feature = "inspector")]
        let (strategy, bosses) = (self.strategy_notes().count(), self.known_attacks());
        #[cfg(not(feature = "inspector"))]
        let (strategy, bosses) = (0, 0);
        [
            strategy,
            bosses,
            self.workspaces.store.entries.len(),
            self.saves.runs.entries.len(),
            self.saves.every_save().count(),
        ]
    }

    pub(super) fn find_named(&self, kind: &str, name: &str) -> Option<Named> {
        let mut things = self.named_things();
        things.retain(|thing| thing.kind == kind);
        let exact = things.iter().position(|thing| thing.name == name);
        let lower = name.to_lowercase();
        let at = exact.or_else(|| things.iter().position(|t| t.name.to_lowercase() == lower))?;
        Some(things.swap_remove(at))
    }

    /// Every link in `text` that leads somewhere.
    pub(super) fn note_links(&mut self, about: &About, text: &str) -> Vec<NoteLink> {
        let found = links::parse(text).into_iter();
        let found = found.filter_map(|(range, inner)| {
            let (id, name) = self.note_link(about, inner)?;
            Some(NoteLink { range, id, name })
        });
        found.collect()
    }

    /// What the link in brackets opens, and its name.
    pub(in crate::app) fn note_link(
        &mut self,
        about: &About,
        inner: &str,
    ) -> Option<(String, String)> {
        if let Some((kind, name)) = named(inner) {
            let thing = self.find_named(kind, name)?;
            return Some((format!("app|{kind}|{}", thing.name), thing.name));
        }
        if let Some((index, at)) = super::video::reference(inner) {
            let time = at
                .map(|t| format!(" @ {}", veyveytool_notes::timestamp(t)))
                .unwrap_or_default();
            let name = match self.video_at(about, index) {
                Some(veyveytool_notes::Media::Video {
                    source, caption, ..
                }) if !source.starts_with("missing:") => {
                    if caption.is_empty() {
                        source.rsplit(['/', '\\']).next()?.to_owned()
                    } else {
                        caption
                    }
                }
                _ => format!("video {index}"),
            };
            return Some((format!("video|{inner}"), format!("{name}{time}")));
        }
        #[cfg(feature = "inspector")]
        if let Some((title, note)) = self.reference_scope(about)
            && let Some(name) = self.reference_name(title, note, inner)
        {
            return Some((format!("ref|{inner}"), name));
        }
        let target = self.resolve_link(&about.games, inner)?;
        Some((map::link_id(&target), target.name().to_owned()))
    }

    /// Opens a note where it's shown.
    pub(super) fn go_to_note(
        &mut self,
        note: NoteKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match note {
            NoteKey::Workspace(id) => self.action(Action::OpenCustom(id), window, cx),
            #[cfg(feature = "inspector")]
            NoteKey::Strategy(title, id) => self.open_strategy(title, id, window, cx),
            NoteKey::Place(edition, notes, place) => {
                let game = edition.backend();
                if (self.maps.instances.active(edition)).is_none_or(|active| active.id != notes) {
                    self.map_action(map::MapAction::Instance(game, notes), window, cx);
                }
                let index = self.geometry(game).and_then(|geometry| {
                    let mut places = geometry.pack.places.iter();
                    places.position(|p| geometry.pack.annotation_target(p) == place)
                });
                self.action(Action::Go(Destination::Game(game)), window, cx);
                self.action(Action::Go(Destination::Feature(Section::Map)), window, cx);
                if index.is_some() {
                    let show = map::MapAction::Select(game, index, true);
                    self.action(Action::Map(show), window, cx);
                }
            }
            NoteKey::Save(entry) => {
                self.action(Action::Saves(saves::SavesAction::Reveal(entry)), window, cx);
            }
            NoteKey::Split { run, split } => self.open_split(&run, split, cx),
        }
        cx.notify();
    }

    /// Reads the links of a note again, after its text or they changed.
    pub(in crate::app) fn refresh_note(
        &mut self,
        state: &Entity<TextareaState>,
        about: About,
        cx: &mut Context<Self>,
    ) {
        let text = state.read(cx).value();
        let tokens = (self.note_links(&about, &text).into_iter()).map(|link| {
            let source = text[link.range.clone()].to_owned();
            (
                link.range,
                InlineToken::new(link.id, source).with_label(link.name),
            )
        });
        self.set_note_tokens(state, about, tokens.collect(), cx);
        self.read_videos(state, cx);
    }

    pub(super) fn open_note_link(
        &mut self,
        about: &About,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match id.split_once('|') {
            Some(("video", inner)) => {
                if let Some((index, at)) = super::video::reference(inner)
                    && let Some(media) = self.video_at(about, index)
                {
                    self.play_video(media, at, cx);
                } else {
                    self.set_status(format!("Missing video: {inner}"), true);
                }
            }
            Some(("app", link)) => {
                let thing =
                    (link.split_once('|')).and_then(|(kind, name)| self.find_named(kind, name));
                match thing {
                    Some(thing) => self.action(thing.action, window, cx),
                    None => self.set_status("It doesn't exist anymore".into(), true),
                }
            }
            #[cfg(feature = "inspector")]
            Some(("ref", inner)) => {
                if let Some((title, note)) = self.reference_scope(about) {
                    self.open_reference(title, note, inner, window, cx);
                }
            }
            _ => self.open_link(id, window, cx),
        }
        cx.notify();
    }

    /// A note's text box, with its links as chips that open what they name.
    pub(in crate::app) fn note_editor(
        &mut self,
        state: &Entity<TextareaState>,
        size: EditorSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let desktop = cx.entity().downgrade();
        let clicked = state.entity_id();
        let text_box = gpui::component::input::Textarea::new(state)
            .token(|token, _, _| {
                let icon = icon_of(token.token().id().as_ref());
                gpui::component::input::InputToken::new(token)
                    .icon(gpui::component::Icon::default().path(icon))
                    .text_color(WARNING.rgb())
            })
            .on_token_click(move |event, window, cx| {
                let id = event.token().id().to_string();
                let _ = desktop.update(cx, |this, cx| {
                    if let Some(about) = this.notes.about(clicked) {
                        this.open_note_link(&about, &id, window, cx);
                    }
                });
            });
        self.note_box(state, text_box, size, window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::named;

    #[test]
    fn only_kinds_of_the_app_are_named() {
        assert_eq!(named("save: Margit/start"), Some(("save", "Margit/start")));
        assert_eq!(named("run:Any%"), Some(("run", "Any%")));
        assert_eq!(named("DS2: Majula"), None);
        assert_eq!(named("attack:3000"), None);
        assert_eq!(named("Margit"), None);
    }
}
