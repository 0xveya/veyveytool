//! Markdown owns text layout, including the lines that wrap around a chip.
use super::{
    links::{glyph, named},
    pictures::Source,
    *,
};
use gpui::base::text::{
    MarkdownExtensions, MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast::Node,
};
use std::sync::Arc;
use veyveytool_core::maps::links::Target;
use veyveytool_note_files::preview::{self, Object, Preview};

pub(super) struct Toggle {
    after: u64,
    at: usize,
    old: u8,
}

pub(super) struct Document {
    text: SharedString,
    markdown: SharedString,
    preview: Arc<Preview>,
    revision: u64,
}

impl Document {
    fn new(text: SharedString) -> Self {
        let mut preview = preview::prepare(&text);
        let markdown = std::mem::take(&mut preview.markdown).into();
        let revision = veyveytool_notes::content_hash(text.as_bytes());
        Self {
            text,
            markdown,
            preview: Arc::new(preview),
            revision,
        }
    }
}

#[derive(Clone)]
struct References {
    desktop: WeakEntity<Desktop>,
    editor: EntityId,
    preview: Arc<Preview>,
}

enum Inline {
    Link(String),
    Image(String),
    Literal,
}

impl References {
    fn object(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<&Object> {
        self.preview
            .object(cx.offset() + node.position()?.start.offset)
    }

    fn render_links(
        &self,
        links: &[String],
        start: usize,
        cards: bool,
        cx: &mut App,
    ) -> AnyElement {
        self.desktop
            .update(cx, |this, cx| {
                let Some(about) = this.notes.about(self.editor) else {
                    return div().into_any_element();
                };
                let mut items = links.iter().enumerate().map(|(i, link)| {
                    let key = format!("ref-{:?}-{start}-{i}", self.editor);
                    this.render_link(key, &about, link, cards, cx)
                });
                if cards {
                    row()
                        .w_full()
                        .gap_2()
                        .flex_wrap()
                        .children(items)
                        .into_any_element()
                } else {
                    items.next().unwrap_or_else(|| div().into_any_element())
                }
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}

impl MarkdownPlugin for References {
    fn name(&self) -> &str {
        "note-link"
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let source = cx.node_source(node)?;
        let data = match node {
            Node::Link(_) if source == "[](#note)" => {
                let Object::Chip(link) = self.object(node, cx)? else {
                    return None;
                };
                Inline::Link(link.clone())
            }
            Node::Image(image) => preview::image_name(&image.url)
                .map_or(Inline::Literal, |name| Inline::Image(name.to_owned())),
            Node::ImageReference(_) => Inline::Literal,
            _ => return None,
        };
        let text = match &data {
            Inline::Link(link) => format!("[[{link}]]"),
            _ => source.to_owned(),
        };
        Some(MarkdownNode::new(self.name(), data).text(text))
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, cx: &mut App) -> impl IntoElement {
        match node.data::<Inline>() {
            Some(Inline::Link(link)) => self.render_links(
                std::slice::from_ref(link),
                node.source_range().map_or(0, |r| r.start),
                false,
                cx,
            ),
            Some(Inline::Image(name)) => {
                let picture = self
                    .desktop
                    .upgrade()
                    .map(|d| d.read(cx).notes.pictures.view(Source::Image(name.clone())));
                div()
                    .w(dp(340.))
                    .max_w_full()
                    .h(dp(190.))
                    .children(picture)
                    .into_any_element()
            }
            _ => label(node.as_text().to_owned()).into_any_element(),
        }
    }
}

impl Desktop {
    pub(in crate::app) fn rendered_note(
        &mut self,
        state: &Entity<TextareaState>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text = state.read(cx).value();
        if text.trim().is_empty() {
            return muted("Nothing written yet").into_any_element();
        }
        #[cfg(feature = "inspector")]
        self.ensure_notes(cx);
        let id = state.entity_id();
        let Some(editor) = self.notes.editors.get_mut(&id) else {
            return div().into_any_element();
        };
        if editor.document.as_ref().is_none_or(|doc| doc.text != text) {
            editor.document = Some(Document::new(text));
        }
        let doc = editor.document.as_ref().expect("prepared above");
        let refs = References {
            desktop: cx.weak_entity(),
            editor: id,
            preview: doc.preview.clone(),
        };
        let parser = refs.clone();
        let extensions = MarkdownExtensions::default()
            .raw_html(false)
            .plugin(refs.clone())
            .block_parser(move |node, cx| {
                if !matches!(node, Node::Paragraph(_)) || cx.node_source(node)? != "[](#note)" {
                    return None;
                }
                let Object::Cards(cards) = parser.object(node, cx)? else {
                    return None;
                };
                Some(MarkdownNode::new("cards", cards.clone()))
            })
            .block_renderer("cards", move |node, _, cx| {
                let cards = node.data::<Vec<String>>().map_or(&[][..], Vec::as_slice);
                refs.render_links(cards, node.source_range().map_or(0, |r| r.start), true, cx)
            })
            .parser_revision(doc.revision);
        let source = doc.text.clone();
        let offsets = doc.preview.clone();
        let target = state.downgrade();
        let desktop = cx.weak_entity();
        let read = self.persistence.note_mode == saver::NoteMode::Read;
        let focus = editor.read_focus.clone();
        let view = gpui::component::text::TextView::markdown(
            SharedString::from(format!("note-preview-{id:?}")),
            doc.markdown.clone(),
        )
        .markdown_extensions(extensions)
        .on_task_toggle(move |event, window, cx| {
            let Some(state) = target.upgrade().filter(|s| s.read(cx).value() == source) else {
                return;
            };
            let Some(at) = offsets.task(&source, event.marker_range(), event.checked()) else {
                return;
            };
            let _ = desktop.update(cx, |this, cx| {
                let mark = if event.checked() { "x" } else { " " };
                this.change_note(&state, at..at + 1, mark.into(), window, cx);
                if read && let Some(editor) = this.notes.editors.get_mut(&id) {
                    editor.toggles.push(Toggle {
                        after: veyveytool_notes::content_hash(state.read(cx).value().as_bytes()),
                        at,
                        old: source.as_bytes()[at],
                    });
                    window.focus(&editor.read_focus, cx);
                } else {
                    state.update(cx, |state, cx| state.focus(window, cx));
                }
            });
        })
        // Even a nested or reference-style image must never use GPUI's URI loader.
        .image_source(|_| ImageSource::Custom(Arc::new(|_, _| None)));
        if !read {
            return view.into_any_element();
        }
        // In Read there is no text area in the dispatch tree for Ctrl+Z.
        div()
            .track_focus(&focus)
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if key.key != "z"
                    || !key.modifiers.control
                    || key.modifiers.shift
                    || key.modifiers.alt
                {
                    return;
                }
                let Some(editor) = this.notes.editors.get_mut(&id) else {
                    return;
                };
                if let Some(Toggle { at, old, after }) = editor.toggles.pop()
                    && let Some(state) = editor.state.upgrade()
                {
                    if veyveytool_notes::content_hash(state.read(cx).value().as_bytes()) != after {
                        editor.toggles.clear();
                        return;
                    }
                    this.change_note(&state, at..at + 1, char::from(old).to_string(), window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(view)
            .into_any_element()
    }

    pub(in crate::app) fn compact_note(
        &mut self,
        state: &Entity<TextareaState>,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mode = self.note_display_mode(cx);
        column()
            .w_full()
            .min_w_0()
            .gap_1()
            .child(self.note_modes(&format!("{:?}", state.entity_id()), cx))
            .when(mode.editor(), |d| {
                d.child(self.note_editor(state, EditorSize::Height(height), window, cx))
            })
            .when(mode.rendered(), |d| d.child(self.rendered_note(state, cx)))
    }
}

#[derive(Default)]
pub(in crate::app) struct Card {
    pub(in crate::app) name: String,
    pub(in crate::app) kind: &'static str,
    pub(in crate::app) detail: String,
    pub(in crate::app) picture: Option<AnyElement>,
    pub(in crate::app) extra: Option<(&'static str, Action)>,
}

impl Desktop {
    fn link_card(
        &mut self,
        about: &About,
        inner: &str,
        large: bool,
        cx: &mut Context<Self>,
    ) -> Option<Card> {
        if let Some((kind, name)) = named(inner) {
            let thing = self.find_named(kind, name)?;
            let extra = match thing.action {
                Action::Saves(saves::SavesAction::Reveal(entry)) => {
                    Some(("Load", Action::Saves(saves::SavesAction::Load(entry))))
                }
                _ => None,
            };
            return Some(Card {
                name: thing.name,
                kind,
                detail: thing.detail,
                extra,
                ..Default::default()
            });
        }
        if let Some((index, at)) = super::video::reference(inner) {
            let mut card = Card::default();
            let veyveytool_notes::Media::Video {
                source,
                start,
                caption,
            } = self.video_at(about, index)?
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
            card.detail = veyveytool_notes::timestamp(at.unwrap_or(start));
            if large {
                card.picture = Some(
                    row()
                        .size_full()
                        .justify_center()
                        .child(icon("play").size(dp(32.)).text_color(rgb(0xffffff)))
                        .into_any_element(),
                );
            }
            return Some(card);
        }
        #[cfg(feature = "inspector")]
        if let Some(reference) = veyveytool_notes::references(&format!("[[{inner}]]")).pop() {
            return self.reference_card(about, &reference, large, cx);
        }
        #[cfg(not(feature = "inspector"))]
        let _ = cx;
        let target = self.resolve_link(&about.games, inner)?;
        let mut card = Card {
            name: target.name().into(),
            kind: "item",
            ..Default::default()
        };
        if let Target::Place { game, place, .. } = target {
            card.kind = "place";
            if large {
                let backend = game.backend();
                if self.snapshot.game == Some(backend)
                    && self.ready()
                    && let Ok(pack) = veyveytool_core::maps::library::pack(game)
                    && let Some(i) = pack
                        .places
                        .iter()
                        .position(|p| p.id == place.place_id && !p.destination_id.is_empty())
                {
                    card.extra = Some(("Go to", Action::Map(map::MapAction::Warp(backend, i))));
                }
                card.picture = Some(self.notes.pictures.view(Source::Map(game, place.place_id)));
            }
        }
        Some(card)
    }

    fn render_link(
        &mut self,
        key: String,
        about: &About,
        inner: &str,
        large: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(card) = self.link_card(about, inner, large, cx) else {
            return label(format!("Missing {}", inner.replacen(':', " · ", 1)))
                .text_color(BAD.rgb())
                .max_w_full()
                .truncate()
                .into_any_element();
        };
        let glyph = match card.kind {
            "place" => "map",
            "attack" => "play",
            "video" => "videocam",
            "image" => "image",
            "act" => "flow",
            "boss" => "target",
            "item" => "items",
            kind => glyph(kind),
        };
        let about = about.clone();
        let inner = inner.to_owned();
        let detail = card.detail;
        let name = card.name;
        let open = cx.listener(move |this, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            if let Some((id, _)) = this.note_link(&about, &inner) {
                this.open_note_link(&about, &id, window, cx);
            }
        });
        let symbol = icon(glyph)
            .size(dp(14.))
            .flex_shrink_0()
            .text_color(ACCENT.rgb())
            .into_any_element();
        let title = label(name.clone())
            .truncate()
            .min_w_0()
            .text_size(dp(13.))
            .text_color(TEXT.rgb());
        if !large {
            return row()
                .id(SharedString::from(key))
                .rounded_sm()
                .h(dp(22.))
                .max_w(dp(206.))
                .px_1()
                .gap_1()
                .bg(POPUP.rgb())
                .hover(|d| d.bg(POPUP_HOVER.rgb()))
                .cursor_pointer()
                .child(card.picture.map_or(symbol, |p| {
                    div().w(dp(30.)).h(dp(20.)).child(p).into_any_element()
                }))
                .child(title)
                .on_click(open)
                .into_any_element();
        }
        let mut footer = row()
            .w_full()
            .px_2()
            .gap_1p5()
            .h(dp(34.))
            .child(symbol)
            .child(title.flex_1());
        if !detail.is_empty() {
            footer = footer.child(
                muted(detail)
                    .max_w(relative(0.52))
                    .truncate()
                    .text_size(dp(11.)),
            );
        }
        if let Some((caption, action)) = card.extra {
            footer = footer.child(
                self.button(format!("{key}-extra"), caption, action, true, cx)
                    .xsmall()
                    .ghost(),
            );
        }
        column()
            .id(SharedString::from(key))
            .w(dp(256.))
            .max_w_full()
            .min_w_0()
            .rounded_md()
            .overflow_hidden()
            .bg(TILE.rgb())
            .hover(|d| d.bg(POPUP.rgb()))
            .cursor_pointer()
            .children(
                card.picture
                    .map(|p| div().w_full().h(dp(128.)).bg(rgb(0x0b0b10)).child(p)),
            )
            .child(footer)
            .on_click(open)
            .tooltip(move |window, cx| widgets::tip(name.clone(), window, cx))
            .into_any_element()
    }
}
