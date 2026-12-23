//! The 3D map's toolbars: the map selector above the viewport, and the view
//! menu, shading and help buttons floating in it.
use super::*;
use gpui::component::menu::PopupMenu;

/// Shadings offered in the viewport, Blender style.
const SHADINGS: [(MapShading, &str); 4] = [
    (MapShading::Wireframe, "Wireframe · hidden-line edges"),
    (MapShading::MatCap, "MatCap · Blender studio clay"),
    (
        MapShading::Depth,
        "Depth · foreground / background separation",
    ),
    (MapShading::Textured, "Textured · full-res map textures"),
];

/// A checkable entry of the view menu: name, whether it is on, what it does.
type ViewToggle = (&'static str, bool, Map3dAction);

/// What the view menu shows, taken when it is drawn.
struct ViewMenu {
    game: Game,
    toggles: [ViewToggle; 11],
    has_cuts: bool,
    full_res: bool,
    nav: MapNavigation,
}

impl ViewMenu {
    fn new(m: &Map3dState, game: Game) -> Self {
        Self {
            game,
            toggles: [
                (
                    "Map pieces",
                    m.display.layers.has(MapLayers::MAP_PIECES),
                    Map3dAction::ToggleLayer(MapLayers::MAP_PIECES),
                ),
                (
                    "Objects",
                    m.display.layers.has(MapLayers::OBJECTS),
                    Map3dAction::ToggleLayer(MapLayers::OBJECTS),
                ),
                (
                    "Enemies",
                    m.display.layers.has(MapLayers::ENEMIES),
                    Map3dAction::ToggleLayer(MapLayers::ENEMIES),
                ),
                (
                    "Triggers (T)",
                    m.display.layers.has(MapLayers::REGIONS),
                    Map3dAction::ToggleLayer(MapLayers::REGIONS),
                ),
                (
                    "Grid",
                    m.display.layers.has(MapLayers::GRID),
                    Map3dAction::ToggleLayer(MapLayers::GRID),
                ),
                ("Markers", m.display.markers, Map3dAction::ToggleMarkers),
                ("Labels", m.display.labels, Map3dAction::ToggleLabels),
                ("Gizmo", m.display.gizmo, Map3dAction::ToggleGizmo),
                (
                    "Cut ceilings (C)",
                    m.cuts.top.is_some(),
                    Map3dAction::ToggleCutTop(game),
                ),
                (
                    "Cut floors (B)",
                    m.cuts.bottom.is_some(),
                    Map3dAction::ToggleCutBottom(game),
                ),
                ("Orthographic", m.camera.ortho, Map3dAction::ToggleOrtho),
            ],
            has_cuts: m.cuts.any(),
            full_res: m.display.full_res(),
            nav: m.nav,
        }
    }

    fn fill(&self, mut menu: PopupMenu, desktop: &Entity<Desktop>) -> PopupMenu {
        for (name, checked, action) in &self.toggles {
            menu = menu.item(
                Desktop::menu_action(desktop, (*name).to_owned(), Action::Map3d(action.clone()))
                    .checked(*checked),
            );
        }
        if self.has_cuts {
            menu = menu.item(Desktop::menu_action(
                desktop,
                "Reset height cuts (\\)",
                Action::Map3d(Map3dAction::ResetCuts),
            ));
        }
        menu = menu
            .separator()
            .item(
                Desktop::menu_action(
                    desktop,
                    "Simplified (instant)",
                    Action::Map3d(Map3dAction::SetDetail(MapDetail::Simplified)),
                )
                .checked(!self.full_res),
            )
            .item(
                Desktop::menu_action(
                    desktop,
                    "Full res (textured)",
                    Action::Map3d(Map3dAction::SetDetail(MapDetail::FullRes {
                        max_texture: 512,
                    })),
                )
                .checked(self.full_res),
            )
            .separator();
        for (name, speed) in ZOOM_SPEEDS {
            menu = menu.item(
                Desktop::menu_action(
                    desktop,
                    format!("Zoom speed: {name}"),
                    Action::Map3d(Map3dAction::SetZoomSpeed(speed)),
                )
                .checked((self.nav.zoom_speed - speed).abs() < 0.01),
            );
        }
        menu = menu
            .item(
                Desktop::menu_action(
                    desktop,
                    "Zoom to mouse position",
                    Action::Map3d(Map3dAction::ToggleZoomToMouse),
                )
                .checked(self.nav.zoom_to_mouse),
            )
            .item(
                Desktop::menu_action(
                    desktop,
                    "Invert zoom direction",
                    Action::Map3d(Map3dAction::ToggleInvertZoom),
                )
                .checked(self.nav.invert_zoom),
            )
            .separator()
            .item(Desktop::menu_action(
                desktop,
                "Frame all (Home)",
                Action::Map3d(Map3dAction::FitCamera),
            ))
            .item(Desktop::menu_action(
                desktop,
                "Frame selected (F)",
                Action::Map3d(Map3dAction::FrameSelected(self.game)),
            ));
        menu.min_w(px(190.))
    }
}

/// A little ball shaded the way the mode shades the map.
fn shading_sphere(mode: MapShading, active: bool) -> AnyElement {
    match mode {
        MapShading::Wireframe => div()
            .relative()
            .size(px(14.))
            .rounded_full()
            .border_1()
            .border_color(rgb(if active { 0xffffff } else { 0xa8a4b2 }))
            .child(
                div()
                    .absolute()
                    .left(px(5.5))
                    .top(px(0.))
                    .w(px(1.))
                    .h(px(12.))
                    .bg(rgb(if active { 0xffffff } else { 0x8e8a98 })),
            )
            .child(
                div()
                    .absolute()
                    .left(px(0.))
                    .top(px(5.5))
                    .w(px(12.))
                    .h(px(1.))
                    .bg(rgb(if active { 0xffffff } else { 0x8e8a98 })),
            )
            .into_any_element(),
        MapShading::MatCap => div()
            .relative()
            .size(px(14.))
            .rounded_full()
            .bg(rgb(0xa39c96))
            .border_1()
            .border_color(rgb(if active { 0xffffff } else { 0x5c5856 }))
            .child(
                div()
                    .absolute()
                    .left(px(2.5))
                    .top(px(2.))
                    .size(px(5.))
                    .rounded_full()
                    .bg(rgb(0xe8e2db)),
            )
            .into_any_element(),
        MapShading::Depth => div()
            .relative()
            .size(px(14.))
            .rounded_full()
            .overflow_hidden()
            .bg(rgb(0x2d6878))
            .border_1()
            .border_color(rgb(if active { 0xffffff } else { 0x457d8c }))
            .child(
                div()
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .w(px(7.))
                    .h(px(14.))
                    .bg(rgb(0xe8c48e)),
            )
            .into_any_element(),
        MapShading::Textured => div()
            .relative()
            .size(px(14.))
            .rounded_full()
            .overflow_hidden()
            .bg(rgb(0x4f6853))
            .border_1()
            .border_color(rgb(if active { 0xffffff } else { 0x6f8772 }))
            .child(
                div()
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .w(px(7.))
                    .h(px(7.))
                    .bg(rgb(0x8fa876)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(7.))
                    .top(px(7.))
                    .w(px(7.))
                    .h(px(7.))
                    .bg(rgb(0x8fa876)),
            )
            .into_any_element(),
    }
}

impl Desktop {
    pub(in crate::app) fn map3d_toolbar(&mut self, game: Game, cx: &mut Context<Self>) -> Div {
        let Some(title) = game_to_title(game) else {
            return row().gap_2().child(
                self.button(
                    "map-mode-2d",
                    "2D",
                    Action::Map3d(Map3dAction::Toggle3d(game)),
                    true,
                    cx,
                )
                .small()
                .ghost(),
            );
        };
        self.ensure_catalog_for(title, cx);
        let maps: Arc<[MapInfo]> = self
            .inspector_catalog_arc(title)
            .map(|c| c.maps())
            .unwrap_or_default();
        let player_map = if self.snapshot.game == Some(game) && self.snapshot.connection.is_some() {
            self.snapshot
                .player
                .as_ref()
                .and_then(|p| resolve_player_map_id(&maps, p.map))
        } else {
            None
        };
        let current_map = self
            .maps
            .map3d
            .selected_map
            .get(&title)
            .cloned()
            .or(player_map)
            .or_else(|| maps.first().map(|m| m.id.clone()));

        let map_label = current_map
            .map(|id| {
                maps.iter()
                    .find(|m| m.id == id)
                    .and_then(|m| m.name.clone())
                    .unwrap_or(id)
            })
            .unwrap_or_else(|| "Select map".to_string());
        let map_picker = Button::new("map3d-picker")
            .small()
            .ghost()
            .selected(self.maps.map3d.picker.open)
            .label(map_label)
            .dropdown_caret(true)
            .tooltip("Fuzzy map picker · M")
            .on_click(cx.listener(|this, _, _, cx| {
                this.map3d_action(Map3dAction::ToggleMapPicker, cx);
            }));

        row()
            .gap_2()
            .child(
                row()
                    .gap_1()
                    .child(
                        self.button(
                            "map-toggle-2d",
                            "2D",
                            Action::Map3d(Map3dAction::Toggle3d(game)),
                            true,
                            cx,
                        )
                        .small()
                        .ghost(),
                    )
                    .child(
                        Button::new("map-toggle-3d-active")
                            .small()
                            .ghost()
                            .selected(true)
                            .label("3D"),
                    ),
            )
            .child(map_picker)
    }

    /// Floating Blender-style viewport overlay (top-left): Settings gear dropdown
    /// for all layers/overlays, shading sphere cluster, and quick Pin Note button.
    pub(super) fn map3d_viewport_toolbar(&self, game: Game, cx: &Context<Self>) -> AnyElement {
        let pin_note = self
            .icon_button(
                "map3d-pin-note-btn",
                "pin",
                "Pin a location note at the current 3D focus point",
                Action::Map3d(Map3dAction::PinNoteAtCamera(game)),
                true,
                cx,
            )
            .small();

        let help_btn = Button::new("map3d-help-btn")
            .ghost()
            .small()
            .selected(self.maps.map3d.show_help)
            .label("?")
            .tooltip("3D map controls · ?")
            .accessibility_label("3D map controls")
            .on_click(cx.listener(|this, _, _, cx| {
                this.map3d_action(Map3dAction::ToggleHelp, cx);
            }));

        row()
            .absolute()
            .top_2()
            .left_2()
            .gap_1p5()
            .items_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                row()
                    .gap_1()
                    .rounded_md()
                    .bg(rgba(0x09090bd9))
                    .child(self.map3d_view_menu(game, cx))
                    .child(pin_note),
            )
            .child(self.map3d_shading_buttons(cx))
            .child(div().rounded_md().bg(rgba(0x09090bd9)).child(help_btn))
            .into_any_element()
    }

    fn map3d_view_menu(&self, game: Game, cx: &Context<Self>) -> impl IntoElement {
        let desktop = cx.entity();
        let view = ViewMenu::new(&self.maps.map3d, game);
        Button::new("map3d-view-settings")
            .ghost()
            .small()
            .icon(icon("settings"))
            .tooltip("Layers, grid, gizmo and view options")
            .accessibility_label("View")
            .dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, _| view.fill(menu, &desktop))
    }

    fn map3d_shading_buttons(&self, cx: &Context<Self>) -> Div {
        let shading = self.maps.map3d.display.shading;
        let accent = self.ui.appearance.accent();
        row()
            .gap_1()
            .px_1p5()
            .py_0p5()
            .items_center()
            .rounded_md()
            .bg(rgba(0x09090bd9))
            .children(SHADINGS.map(|(mode, tip)| {
                let active = shading == mode;
                div()
                    .id(SharedString::from(format!("map3d-sphere-{mode:?}")))
                    .p(px(3.))
                    .rounded(px(4.))
                    .when(active, |d| d.bg(rgba((accent << 8) | 0x38)))
                    .hover(|d| d.bg(rgb(HOVER)))
                    .cursor_pointer()
                    .tooltip(move |window, cx| {
                        gpui::component::tooltip::Tooltip::new(tip).build(window, cx)
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.map3d_action(Map3dAction::SetShading(mode), cx);
                    }))
                    .child(shading_sphere(mode, active))
            }))
    }
}
