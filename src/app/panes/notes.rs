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
                let mut state = TextareaState::new(window, cx).placeholder("Notes");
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
                    this.refresh_note(state, this.about_workspace(id), cx);
                }
            });
            self.refresh_note(&state, self.about_workspace(id), cx);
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
            let about = self.about_workspace(id);
            let markdown = self.note_markdown(&about, &text);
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
                        markdown,
                    )
                    .into_any_element()
                })
                .into_any_element()
        });
        let editor = mode
            .editor()
            .then(|| self.note_editor(&state, EditorSize::Fill, window, cx));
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
                        .bg(DIVIDER.rgb()),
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
                .child(self.note_file_buttons(
                    &format!("workspace-{id}"),
                    Some(veyveytool_note_files::Selection::Workspace(id)),
                    cx,
                ))
                .px_1(),
            )
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element();
        let frame = PaneFrame {
            scope: Scope::Custom(id),
            slot: Slot::Notes,
            title: "Notes".into(),
            lead: None,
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
            .border_color(BORDER.rgb())
            .child(icon("dashboard").size(dp(28.)).text_color(MUTED.rgb()))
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

    /// The notes of a workspace, with the games they can link into.
    pub(in crate::app) fn about_workspace(&self, id: u64) -> About {
        let scope = (self.workspaces.store.get(id)).map_or_else(Default::default, |w| w.scope());
        About {
            key: NoteKey::Workspace(id),
            games: super::super::map::scope_games(&scope, self.context().game),
        }
    }
}
