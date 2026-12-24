use super::frame::PaneFrame;
use super::*;

impl Desktop {
    /// Free-form notes for a custom workspace; saved shortly after typing.
    pub(super) fn notes_view(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use gpui::component::input::TextareaState;
        if !self.workspaces.notes.contains_key(&id) {
            let text = self
                .workspaces
                .store
                .get(id)
                .map(|w| w.notes.clone())
                .unwrap_or_default();
            let state = cx.new(|cx| {
                let mut state = TextareaState::new(window, cx)
                    .placeholder("Notes · Markdown · [[links]] to places, bosses and items");
                state.set_value(text, window, cx);
                state
            });
            let subscription = cx.subscribe_in(&state, window, move |this, state, event, _, cx| {
                if let InputEvent::Change = event {
                    let value = state.read(cx).value().to_string();
                    if let Some(workspace) = this.workspaces.store.get_mut(id) {
                        workspace.notes = value;
                    }
                    this.schedule_custom_save(cx);
                    let games = this.note_games(id);
                    this.refresh_note_tokens(state, &games, cx);
                }
            });
            let games = self.note_games(id);
            self.refresh_note_tokens(&state, &games, cx);
            self.workspaces.notes.insert(
                id,
                NotesEntry {
                    state,
                    _subscription: subscription,
                },
            );
        }
        let state = self.workspaces.notes[&id].state.clone();
        let mode = self.persistence.note_mode;
        let preview = mode.rendered().then(|| {
            let text = state.read(cx).value().to_string();
            let games = self.note_games(id);
            let names: std::collections::HashMap<String, String> = self
                .resolve_links(&games, &text)
                .into_iter()
                .map(|(range, target)| {
                    let inner = text[range].trim_start_matches("[[").trim_end_matches("]]");
                    (inner.to_owned(), target.name().to_owned())
                })
                .collect();
            let scroll = self
                .ui
                .scrolls
                .entry(format!("notes-preview-{id}"))
                .or_default()
                .clone();
            div()
                .id(SharedString::from(format!("notes-preview-{id}")))
                .size_full()
                .px_2()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .vertical_scrollbar(&scroll)
                .child(if text.trim().is_empty() {
                    muted("Nothing written yet").into_any_element()
                } else {
                    gpui::component::text::TextView::markdown(
                        SharedString::from(format!("notes-md-{id}")),
                        super::super::saver::markdown_with_links(&text, |inner| {
                            names.get(inner).cloned()
                        }),
                    )
                    .into_any_element()
                })
                .into_any_element()
        });
        let editor = mode.editor().then(|| {
            self.note_editor(&state, cx)
                .h_full()
                .appearance(false)
                .into_any_element()
        });
        let link = mode.editor().then(|| {
            self.icon_button(
                format!("notes-link-{id}"),
                "add",
                "Insert a [[link]] to a place, boss or item",
                Action::PickLink(super::super::map::LinkTarget::Workspace(id)),
                true,
                cx,
            )
            .small()
            .into_any_element()
        });
        let content = match (editor, preview) {
            (Some(editor), Some(preview)) => column()
                .size_full()
                .child(div().flex_1().min_h_0().child(editor))
                .child(
                    div()
                        .h(dp(1.))
                        .mx_2()
                        .my_1()
                        .flex_shrink_0()
                        .bg(rgb(DIVIDER)),
                )
                .child(div().flex_1().min_h_0().child(preview))
                .into_any_element(),
            (Some(only), None) | (None, Some(only)) => only,
            (None, None) => div().into_any_element(),
        };
        let body = column()
            .flex_1()
            .min_h_0()
            .px_1()
            .pt_1()
            .pb_2()
            .gap_1()
            .child(
                self.note_toolbar(
                    &format!("workspace-{id}"),
                    super::super::saver::SaveTarget::Workspaces,
                    link,
                    cx,
                )
                .px_1(),
            )
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element();
        let frame = PaneFrame {
            scope: Scope::Custom(id),
            slot: Slot::Notes,
            title: "Notes".into(),
            controls: None,
            focus: None,
            host: Host::Custom(id),
        };
        self.pane_frame(frame, body, cx)
    }

    pub(in crate::app) fn custom_empty(&self, id: u64, cx: &Context<Self>) -> AnyElement {
        column()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .rounded_md()
            .border_1()
            .border_dashed()
            .border_color(rgb(BORDER))
            .child(icon("dashboard").size(dp(28.)).text_color(rgb(MUTED)))
            .child(label("This workspace is empty"))
            .child(
                row()
                    .gap_2()
                    .child(
                        self.button(
                            "custom-empty-add",
                            "Add pane",
                            Action::PanePicker(id),
                            true,
                            cx,
                        )
                        .icon(icon("add"))
                        .small()
                        .primary(),
                    )
                    .child(
                        self.button(
                            "custom-empty-notes",
                            "Add notes",
                            Action::AddSlot(id, Slot::Notes),
                            true,
                            cx,
                        )
                        .small()
                        .ghost(),
                    ),
            )
            .into_any_element()
    }

    /// Games a workspace's notes can link into.
    pub(super) fn note_games(&self, id: u64) -> Vec<veyveytool_core::maps::GameEdition> {
        let current = self.context().game;
        self.workspaces
            .store
            .get(id)
            .map(|w| super::super::map::scope_games(&w.scope(), current))
            .unwrap_or_else(|| super::super::map::scope_games(&Default::default(), current))
    }
}
