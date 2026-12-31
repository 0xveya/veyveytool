use super::*;

impl Desktop {
    pub(super) fn practice_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let context = self.context();
        let size = window.viewport_size();
        let compact = size.width < dp(900.) || size.height < dp(600.);
        let toolbar = self.practice_toolbar(context, window, cx);
        // The map and the boss have more to choose from than fits by the title.
        let below =
            size.width < dp(1100.) || matches!(context.section, Section::Map | Section::Inspector);
        let (beside, below) = if below {
            (None, Some(toolbar))
        } else {
            (Some(toolbar), None)
        };
        let header = self.practice_header(context, beside, compact, window, cx);
        #[cfg(feature = "launch")]
        let launch_feedback = self.launch_feedback(cx);
        #[cfg(not(feature = "launch"))]
        let launch_feedback: Option<AnyElement> = None;
        let mut page = column()
            .flex_1()
            .min_h_0()
            .gap_3()
            .px_1()
            .pb_2()
            .when(compact, |s| s.gap_2())
            .children(launch_feedback)
            .children(self.attach_feedback(cx));
        #[cfg(feature = "inspector")]
        let below = below.filter(|_| !self.picks_enemy(context));
        page = page.children(below.map(|toolbar| toolbar.px_3()));
        if let Some(target) = self
            .practice
            .scope_edit
            .as_ref()
            .map(|e| e.target)
            .filter(|t| matches!(t, super::super::map::ScopeTarget::MapInstance(_)))
            && context.section == Section::Map
            && let Some(editor) = self.scope_editor(target, window, cx)
        {
            page = page.child(editor);
        }
        if context.section == Section::Fights {
            page = page
                .children(self.fights_notices(cx))
                .children(self.fights_category_card(context, window, cx));
        }
        let body = match context.section {
            Section::Help => self.help_view(window),
            Section::Diagnostics => self.diagnostics_view(),
            _ => self.layout_view(context, window, cx),
        };
        let body = self.with_drawer(context, body, window, cx);
        column()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(page.child(body))
            .children(self.edit_layers(window, cx))
            .into_any_element()
    }

    fn practice_connection(
        &mut self,
        context: FeatureContext,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let attached = self.snapshot.connection.is_some();
        let (status, status_color) = practice_connection_status(
            attached,
            context.game,
            self.snapshot.player_loaded,
            self.snapshot.ds1_ready,
        );
        #[cfg(feature = "launch")]
        let controls = self.header_game_controls(context.game, false, window, cx);
        #[cfg(not(feature = "launch"))]
        let controls = {
            let _ = window;
            self.button(
                "practice-scan",
                if attached { "Detach" } else { "Attach" },
                if attached {
                    Action::Detach
                } else {
                    Action::AttachRunning
                },
                self.practice.pending.is_none(),
                cx,
            )
            .when(!attached, |s| s.icon(icon("refresh")))
            .accessibility_label(if attached { "Detach" } else { "Attach" })
        };
        row()
            .flex_shrink_0()
            .gap_2()
            .child(if attached {
                label(context.game.to_string())
                    .font_weight(FontWeight::MEDIUM)
                    .px_1()
                    .into_any_element()
            } else {
                div()
                    .w(dp(if compact { 168. } else { 208. }))
                    .flex_shrink_0()
                    .child(self.game_picker(cx))
                    .into_any_element()
            })
            .child(
                row()
                    .flex_shrink_0()
                    .gap_2()
                    .px_1()
                    .child(div().size(dp(8.)).rounded_full().bg(rgb(status_color)))
                    .child(muted(status))
                    .when(self.mock.is_some() && attached, |s| {
                        s.child(muted("Mock").text_size(dp(11.)))
                    }),
            )
            .child(controls)
    }

    /// The page's name, what narrows it down, and the game it is for.
    fn practice_header(
        &mut self,
        context: FeatureContext,
        toolbar: Option<Div>,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let has_layout = !matches!(context.section, Section::Diagnostics | Section::Help);
        page_header()
            .child(
                row()
                    .flex_shrink_0()
                    .gap_2()
                    .mr_2()
                    .child(
                        icon(section_icon(context.section))
                            .size(dp(20.))
                            .text_color(ACCENT.rgb()),
                    )
                    .child(page_title(context.section.label())),
            )
            .map(|s| {
                if has_layout && self.panes.arranging {
                    return s.child(div().flex_1()).child(self.arrange_bar(context, cx));
                }
                s.child(div().flex_1().min_w_0().children(toolbar))
                    .child(self.practice_connection(context, compact, window, cx))
                    .when(has_layout, |s| s.child(self.layouts_menu(context, cx)))
            })
    }

    fn practice_toolbar(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let search = div()
            .w(dp(SEARCH_WIDTH))
            .flex_shrink_1()
            .min_w(dp(140.))
            .child(
                self.input(
                    context,
                    Field::Filter,
                    self.workspace.feature().filter.clone(),
                    if context.section == Section::Camera {
                        "Filter bindings…"
                    } else {
                        "Filter…"
                    },
                    window,
                    cx,
                )
                .prefix(icon("search").text_color(MUTED.rgb()))
                .cleanable(true),
            );
        let mut toolbar = row().flex_wrap().gap_2();
        // Instead of the search, which has nothing to do with it.
        if self.presets.name.is_some() {
            return toolbar.child(self.practice_preset_save_bar(context, window, cx));
        }
        let segment = |this: &Self, id: &'static str, text: &str, action: Action, on: bool| {
            this.button(id, text.to_owned(), action, true, cx)
                .ghost()
                .selected(on)
        };
        match context.section {
            Section::Travel | Section::Items => {
                let library = self.workspace.feature().library;
                let (a, b, a_label, b_label) = if context.section == Section::Travel {
                    (
                        Library::Checkpoints,
                        Library::Bosses,
                        library::checkpoint_label(context.game),
                        "Bosses",
                    )
                } else {
                    (Library::Items, Library::Categories, "Items", "Categories")
                };
                toolbar = toolbar.child(search).child(
                    row()
                        .gap_1()
                        .child(segment(
                            self,
                            "library-a",
                            a_label,
                            Action::Library(context, a),
                            library == a,
                        ))
                        .child(segment(
                            self,
                            "library-b",
                            b_label,
                            Action::Library(context, b),
                            library == b,
                        )),
                );
            }
            Section::Map => {
                let game = context.game;
                let map_toolbar = self.map_toolbar(game, cx);
                toolbar = toolbar.child(search).child(map_toolbar);
            }
            // The boss, its phases and the views of it; the list has a search
            // of its own.
            #[cfg(feature = "inspector")]
            Section::Inspector => {
                if let Some(title) = self.inspector_title(context) {
                    toolbar = toolbar.child(self.encounter_bar(title, window, cx));
                }
            }
            Section::Fights => {
                // These shrink before anything goes to a second line.
                let bounds = self.ui.bounds.entry("fights-bar".into()).or_default();
                let bounds = bounds.clone();
                let pickers = row()
                    .flex_1()
                    .min_w(dp(300.))
                    .gap_2()
                    .on_prepaint(move |now, window, _| {
                        if bounds.replace(now).size.width != now.size.width {
                            window.request_animation_frame();
                        }
                    })
                    .children(self.fights_boss_picker(context, window, cx))
                    .children(self.fights_category_picker(cx))
                    .children(self.fights_filters(window, cx));
                toolbar = toolbar.child(pickers).child(self.fights_recording(cx));
            }
            Section::Diagnostics | Section::Help => {}
            _ => toolbar = toolbar.child(search),
        }
        toolbar
    }

    fn practice_preset_save_bar(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let draft = self.presets.name.clone().unwrap_or_default();
        row()
            .w_full()
            .gap_2()
            .child(muted("Save layout as"))
            .child(
                div().w(dp(220.)).child(
                    self.input(context, Field::PresetName, draft, "Layout name", window, cx)
                        .small(),
                ),
            )
            .child(
                self.button(
                    "preset-save",
                    "Save",
                    Action::ConfirmPreset(context),
                    true,
                    cx,
                )
                .small()
                .primary(),
            )
            .child(
                self.button("preset-cancel", "Cancel", Action::CancelPreset, true, cx)
                    .small()
                    .ghost(),
            )
    }

    pub(super) fn custom_view(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(workspace) = self.workspaces.store.get(id).cloned() else {
            return div().into_any_element();
        };
        let header = self.custom_header(id, &workspace, window, cx);
        let mut page = column().flex_1().min_h_0().gap_3().p_4();
        if let Some((_, path)) = self
            .workspaces
            .image_edit
            .clone()
            .filter(|(edit, _)| *edit == id)
        {
            page = page.child(self.custom_image_editor(id, path, window, cx));
        }
        if let Some(editor) =
            self.scope_editor(super::super::map::ScopeTarget::Workspace(id), window, cx)
        {
            page = page.child(editor);
        }
        page = page.child(self.custom_layout_view(id, window, cx));
        column()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(page)
            .into_any_element()
    }

    fn custom_header(
        &mut self,
        id: u64,
        workspace: &veyveytool_core::custom::CustomWorkspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let add_pane = self
            .button("custom-add", "Add pane", Action::PanePicker(id), true, cx)
            .icon(icon("add"))
            .tooltip("Fuzzy-search and add a pane to this workspace");
        let confirming = self.workspaces.confirm_delete == Some(id);
        let scope = workspace.scope();
        let scope_text = scope.label();
        let place = veyveytool_core::custom::written::place(id);
        let is_own = place.is_none();
        let name = match place {
            Some(place) => row()
                .id("custom-name")
                .gap_2()
                .font_weight(FontWeight::SEMIBOLD)
                .child(workspace.name.clone())
                .child(icon("lock").size(dp(14.)).text_color(MUTED.rgb()))
                .tooltip(move |window, cx| widgets::tip(format!("Set in {place}"), window, cx))
                .into_any_element(),
            None => div()
                .w(dp(260.))
                .child(
                    self.input(
                        self.context(),
                        Field::WorkspaceName(id),
                        workspace.name.clone(),
                        "Workspace name",
                        window,
                        cx,
                    )
                    .appearance(false),
                )
                .into_any_element(),
        };
        page_header()
            .gap_2()
            .child(self.custom_icon_menu(id, workspace, cx))
            .child(name)
            .child(
                self.button(
                    "custom-scope",
                    if scope_text.is_empty() {
                        "Add run or tags".to_string()
                    } else {
                        scope_text
                    },
                    Action::EditScope(super::super::map::ScopeTarget::Workspace(id)),
                    is_own,
                    cx,
                )
                .ghost()
                .small()
                .when(scope.multi_game(), |b| {
                    b.icon(icon("dashboard").size(dp(14.)))
                })
                .tooltip("Which run, category and tags this workspace belongs to"),
            )
            .when(is_own, |header| {
                header.child(self.custom_game_menu(id, workspace.game(), cx))
            })
            .child(div().flex_1())
            .child(self.custom_arrangement_menu(
                id,
                workspace.canvas.enabled,
                workspace.canvas.zoom,
                cx,
            ))
            .child(add_pane)
            .child(self.icon_button(
                "custom-share",
                "copy",
                "Copy share code (paste it in Discord)",
                Action::ExportCustom(id),
                true,
                cx,
            ))
            .child(
                self.icon_button(
                    "custom-delete",
                    "delete",
                    if confirming {
                        "Click again to delete"
                    } else {
                        "Delete workspace"
                    },
                    Action::DeleteCustom(id),
                    is_own,
                    cx,
                )
                .when(confirming, |s| s.danger()),
            )
    }

    fn custom_icon_menu(
        &self,
        id: u64,
        workspace: &veyveytool_core::custom::CustomWorkspace,
        cx: &Context<Self>,
    ) -> AnyElement {
        let desktop = cx.entity();
        let has_image = workspace.image.is_some();
        Button::new("custom-icon")
            .ghost()
            .accessibility_label("Workspace icon")
            .tooltip("Change icon")
            .child(self.workspace_icon(workspace))
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu
                    .item(icons::change_icon(&desktop, icons::workspace(id)).icon(icon("search")))
                    .item(
                        Desktop::menu_action(&desktop, "Paste image", Action::PasteImage(id))
                            .icon(icon("paste")),
                    )
                    .item(
                        Desktop::menu_action(&desktop, "Use an image file", Action::EditImage(id))
                            .icon(icon("image")),
                    );
                if has_image {
                    menu = menu.item(Desktop::menu_action(
                        &desktop,
                        "Remove image",
                        Action::ClearImage(id),
                    ));
                }
                menu
            })
            .into_any_element()
    }

    fn custom_game_menu(&self, id: u64, game: Option<Game>, cx: &Context<Self>) -> AnyElement {
        let mut choices = vec![
            Choice::new("Any game", Action::SetWorkspaceGame(id, None)).checked(game.is_none()),
        ];
        choices.extend(veyveytool_core::custom::GAMES.map(|other| {
            let action = Action::SetWorkspaceGame(id, Some(other));
            Choice::new(other.to_string(), action).checked(game == Some(other))
        }));
        let button = Button::new("custom-game")
            .ghost()
            .small()
            .label(
                game.map(|g| veyveytool_core::custom::game_label(g).to_string())
                    .unwrap_or_else(|| "Any game".into()),
            )
            .tooltip("Which game this workspace appears for");
        Self::choose_with(button, Anchor::TopLeft, choices, cx)
    }

    fn custom_arrangement_menu(
        &self,
        id: u64,
        canvas: bool,
        zoom: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let desktop = cx.entity();
        Button::new("custom-arrangement")
            .ghost()
            .small()
            .label(if canvas {
                format!("Canvas · {:.0}%", zoom * 100.)
            } else {
                "Tiled".to_string()
            })
            .dropdown_caret(true)
            .tooltip("Arrange panes as tiles or as a scrollable, zoomable canvas")
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                menu = menu
                    .item(
                        Desktop::menu_action(&desktop, "Tiled", Action::CanvasMode(id, false))
                            .checked(!canvas),
                    )
                    .item(
                        Desktop::menu_action(&desktop, "Canvas", Action::CanvasMode(id, true))
                            .checked(canvas),
                    );
                if canvas {
                    menu = menu
                        .separator()
                        .item(Desktop::menu_action(
                            &desktop,
                            "Zoom in",
                            Action::CanvasZoom(id, 1.25),
                        ))
                        .item(Desktop::menu_action(
                            &desktop,
                            "Zoom out",
                            Action::CanvasZoom(id, 0.8),
                        ))
                        .item(Desktop::menu_action(
                            &desktop,
                            "Overview",
                            Action::CanvasZoom(id, 0.4 / zoom),
                        ))
                        .item(Desktop::menu_action(
                            &desktop,
                            "Actual size",
                            Action::CanvasZoom(id, 0.),
                        ));
                }
                menu.min_w(dp(260.))
            })
            .into_any_element()
    }

    fn custom_image_editor(
        &mut self,
        id: u64,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        row()
            .gap_2()
            .child(muted("Icon image"))
            .child(
                div().w(dp(420.)).child(
                    self.input(
                        self.context(),
                        Field::ImagePath(id),
                        path,
                        "Path to a PNG, JPG, GIF or SVG",
                        window,
                        cx,
                    )
                    .small(),
                ),
            )
            .child(
                self.button(
                    "image-save",
                    "Use image",
                    Action::ConfirmImage(id),
                    true,
                    cx,
                )
                .small()
                .primary(),
            )
            .child(
                self.button("image-cancel", "Cancel", Action::OpenCustom(id), true, cx)
                    .small()
                    .ghost(),
            )
    }
}

fn practice_connection_status(
    attached: bool,
    game: Game,
    player_loaded: bool,
    ds1_ready: bool,
) -> (&'static str, u32) {
    if !attached {
        return ("Not attached", MUTED.get());
    }
    if game == Game::DarkSouls1 && !player_loaded {
        ("No character", WARNING.get())
    } else if game == Game::DarkSouls1 && !ds1_ready {
        ("Loading", WARNING.get())
    } else {
        ("Attached", GOOD.get())
    }
}

#[cfg(test)]
mod tests {
    use super::{GOOD, Game, MUTED, WARNING, practice_connection_status};

    #[test]
    fn practice_connection_status_reflects_ds1_load_stages() {
        assert_eq!(
            practice_connection_status(false, Game::DarkSouls1, false, false),
            ("Not attached", MUTED.get())
        );
        assert_eq!(
            practice_connection_status(true, Game::DarkSouls1, false, false),
            ("No character", WARNING.get())
        );
        assert_eq!(
            practice_connection_status(true, Game::DarkSouls1, true, false),
            ("Loading", WARNING.get())
        );
        assert_eq!(
            practice_connection_status(true, Game::DarkSouls1, true, true),
            ("Attached", GOOD.get())
        );
        assert_eq!(
            practice_connection_status(true, Game::EldenRing, false, false),
            ("Attached", GOOD.get())
        );
    }
}
