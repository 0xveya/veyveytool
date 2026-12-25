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
        let attached = self.snapshot.connection.is_some();
        let connection = self.practice_connection(context, compact, cx);
        // Narrow windows give the tab strip the whole header and move the
        // connection controls down into the toolbar.
        let (header_connection, toolbar_connection) = if compact {
            (None, Some(connection))
        } else {
            (Some(connection), None)
        };
        let header = self.practice_header(context, size.width < dp(1440.), header_connection, cx);
        let mut page = column()
            .flex_1()
            .min_h_0()
            .gap_3()
            .p_4()
            .when(compact, |s| s.gap_2().p_3());
        if self.snapshot.scanned && !attached {
            page = page.child(self.attach_feedback(cx));
        }
        page = page.child(self.practice_toolbar(context, toolbar_connection, window, cx));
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
        let body = match context.section {
            Section::Help => self.help_view(window),
            Section::Diagnostics => self.diagnostics_view(),
            Section::Events if self.workspace.feature().show_event_log => self.events_view(cx),
            _ => self.layout_view(context, window, cx),
        };
        column()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(page.child(body))
            .into_any_element()
    }

    fn practice_tabs(&self, context: FeatureContext, cx: &Context<Self>) -> Div {
        let mut tabs = row().gap_1().flex_shrink_0();
        for section in Section::ALL
            .into_iter()
            .filter(|s| s.available(context.game))
        {
            if section == Section::AttachOptions {
                tabs = tabs.child(div().w(dp(1.)).h(dp(18.)).mx_1().bg(rgb(BORDER)));
            }
            tabs = tabs.child(
                self.button(
                    format!("tab-{section:?}"),
                    if self.ui.modifiers.alt && self.ui.modifiers.shift {
                        format!(
                            "{}  {}",
                            section.label(),
                            veyveytool_core::keybind::feature(section)
                        )
                    } else {
                        section.label().into()
                    },
                    Action::Go(Destination::Feature(section)),
                    true,
                    cx,
                )
                .ghost()
                .selected(section == context.section),
            );
        }
        tabs
    }

    fn practice_connection(
        &mut self,
        context: FeatureContext,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let attached = self.snapshot.connection.is_some();
        let (status, status_color) = practice_connection_status(
            attached,
            context.game,
            self.snapshot.player_loaded,
            self.snapshot.ds1_ready,
        );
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
            .child(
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
                .accessibility_label(if attached { "Detach" } else { "Attach" }),
            )
    }

    fn practice_header(
        &self,
        context: FeatureContext,
        // Not all tabs may fit.
        crowded: bool,
        header_connection: Option<Div>,
        cx: &Context<Self>,
    ) -> Div {
        let tabs = self.practice_tabs(context, cx);
        page_header()
            .gap_2()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(
                        div()
                            .id("practice-tabs")
                            .size_full()
                            .flex()
                            .items_center()
                            .overflow_x_scroll()
                            .child(tabs.pr_6()),
                    )
                    // Fade the trailing edge so clipped tabs read as scrollable.
                    .child(div().absolute().top_0().right_0().h_full().w(dp(28.)).bg(
                        linear_gradient(
                            90.,
                            linear_color_stop(rgba(BG << 8), 0.),
                            linear_color_stop(rgb(BG), 1.),
                        ),
                    )),
            )
            .when(crowded, |header| {
                use gpui::component::menu::DropdownMenu as _;
                let desktop = cx.entity();
                header.child(
                    Button::new("practice-more")
                        .ghost()
                        .label("More")
                        .dropdown_caret(true)
                        .dropdown_menu(move |mut menu, _, _| {
                            for section in Section::ALL
                                .into_iter()
                                .filter(|s| s.available(context.game))
                            {
                                menu = menu.item(
                                    Self::menu_action(
                                        &desktop,
                                        section.label(),
                                        Action::Go(Destination::Feature(section)),
                                    )
                                    .checked(section == context.section),
                                );
                            }
                            menu
                        }),
                )
            })
            .children(header_connection)
    }

    fn practice_toolbar(
        &mut self,
        context: FeatureContext,
        toolbar_connection: Option<Div>,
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
                .prefix(icon("search").text_color(rgb(MUTED))),
            );
        let mut toolbar = row().flex_shrink_0().flex_wrap().gap_2();
        let segment = |this: &Self, id: &'static str, text: &str, action: Action, on: bool| {
            this.button(id, text.to_owned(), action, true, cx)
                .ghost()
                .selected(on)
        };
        let has_layout = match context.section {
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
                true
            }
            Section::Events => {
                let log = self.workspace.feature().show_event_log;
                toolbar = toolbar.child(search).child(
                    row()
                        .gap_1()
                        .child(segment(
                            self,
                            "event-flags",
                            "Flags",
                            Action::ShowLog(false),
                            !log,
                        ))
                        .child(segment(
                            self,
                            "event-log",
                            "Event log",
                            Action::ShowLog(true),
                            log,
                        )),
                );
                !log
            }
            Section::Map => {
                let game = context.game;
                let map_toolbar = self.map_toolbar(game, cx);
                toolbar = toolbar.child(search).child(map_toolbar);
                true
            }
            // The boss, its phases and the views of it; the list has a search
            // of its own.
            #[cfg(feature = "inspector")]
            Section::Inspector => {
                if let Some(title) = self.inspector_title(context) {
                    toolbar = toolbar.child(self.encounter_bar(title, window, cx));
                }
                true
            }
            Section::Diagnostics | Section::Help => false,
            _ => {
                toolbar = toolbar.child(search);
                true
            }
        };
        let pinned = self.ui.pins.contains(context.section);
        toolbar = toolbar
            .when(context.section != Section::Inspector, |toolbar| {
                toolbar.child(div().flex_1())
            })
            .children(toolbar_connection)
            .child(
                self.icon_button(
                    "pin-current",
                    "pin",
                    if pinned {
                        "Unpin from sidebar"
                    } else {
                        "Pin to sidebar"
                    },
                    Action::Pin(PinEdit::Toggle(context.section)),
                    true,
                    cx,
                )
                .when(pinned, |s| {
                    s.icon(icon("pin").text_color(rgb(self.ui.appearance.accent())))
                }),
            )
            .when(has_layout, |s| s.child(self.layouts_menu(context, cx)));
        if has_layout && self.presets.name.is_some() {
            toolbar = toolbar.child(self.practice_preset_save_bar(context, window, cx));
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
        page_header()
            .gap_2()
            .child(self.custom_icon_menu(id, workspace, cx))
            .child(
                div().w(dp(260.)).child(
                    self.input(
                        self.context(),
                        Field::WorkspaceName(id),
                        workspace.name.clone(),
                        "Workspace name",
                        window,
                        cx,
                    )
                    .appearance(false),
                ),
            )
            .child(
                self.button(
                    "custom-scope",
                    if scope_text.is_empty() {
                        "Add run or tags".to_string()
                    } else {
                        scope_text
                    },
                    Action::EditScope(super::super::map::ScopeTarget::Workspace(id)),
                    true,
                    cx,
                )
                .ghost()
                .small()
                .when(scope.multi_game(), |b| {
                    b.icon(icon("dashboard").size(dp(14.)))
                })
                .tooltip("Which run, category and tags this workspace belongs to"),
            )
            .child(self.custom_game_menu(id, workspace.game(), cx))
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
                    true,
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
            .child(workspace_icon(workspace))
            .dropdown_menu(move |mut menu, _, _| {
                for glyph in WORKSPACE_GLYPHS {
                    menu = menu.item(
                        Desktop::menu_action(
                            &desktop,
                            glyph_label(glyph),
                            Action::SetGlyph(id, glyph),
                        )
                        .icon(icon(glyph)),
                    );
                }
                menu = menu
                    .separator()
                    .item(
                        Desktop::menu_action(&desktop, "Paste image", Action::PasteImage(id))
                            .icon(icon("paste")),
                    )
                    .item(
                        Desktop::menu_action(&desktop, "Use an image file…", Action::EditImage(id))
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
        let desktop = cx.entity();
        Button::new("custom-game")
            .ghost()
            .small()
            .label(
                game.map(|g| veyveytool_core::custom::game_label(g).to_string())
                    .unwrap_or_else(|| "Any game".into()),
            )
            .dropdown_caret(true)
            .tooltip("Which game this workspace appears for")
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.item(Desktop::menu_action(
                    &desktop,
                    "Any game",
                    Action::SetWorkspaceGame(id, None),
                ));
                for game in veyveytool_core::custom::GAMES {
                    menu = menu.item(Desktop::menu_action(
                        &desktop,
                        game.to_string(),
                        Action::SetWorkspaceGame(id, Some(game)),
                    ));
                }
                menu
            })
            .into_any_element()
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
        return ("Not attached", 0x6b6873);
    }
    if game == Game::DarkSouls1 && !player_loaded {
        ("No character", 0xe0b25c)
    } else if game == Game::DarkSouls1 && !ds1_ready {
        ("Loading", 0xe0b25c)
    } else {
        ("Attached", 0x5cc98a)
    }
}

#[cfg(test)]
mod tests {
    use super::{Game, practice_connection_status};

    #[test]
    fn practice_connection_status_reflects_ds1_load_stages() {
        assert_eq!(
            practice_connection_status(false, Game::DarkSouls1, false, false),
            ("Not attached", 0x6b6873)
        );
        assert_eq!(
            practice_connection_status(true, Game::DarkSouls1, false, false),
            ("No character", 0xe0b25c)
        );
        assert_eq!(
            practice_connection_status(true, Game::DarkSouls1, true, false),
            ("Loading", 0xe0b25c)
        );
        assert_eq!(
            practice_connection_status(true, Game::DarkSouls1, true, true),
            ("Attached", 0x5cc98a)
        );
        assert_eq!(
            practice_connection_status(true, Game::EldenRing, false, false),
            ("Attached", 0x5cc98a)
        );
    }
}
