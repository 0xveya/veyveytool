//! Keys and mouse buttons over the 3D viewport.
use super::*;

#[derive(Debug, PartialEq)]
enum Map3dKeyCommand {
    Action(Map3dAction),
    ZoomFactor(f32),
    SetView(View),
}

fn drag_kind_for_modifiers(modifiers: gpui::Modifiers) -> MapDrag {
    if modifiers.control {
        MapDrag::Zoom
    } else if modifiers.shift {
        MapDrag::Pan
    } else {
        MapDrag::Orbit
    }
}

/// Maps a 3D map viewport keystroke to a viewport command.
fn map3d_key_command(
    key: &str,
    modifiers: gpui::Modifiers,
    picker_open: bool,
    help_open: bool,
    game: Game,
) -> Option<Map3dKeyCommand> {
    let gpui::Modifiers {
        control: ctrl,
        shift,
        alt,
        ..
    } = modifiers;
    let step = if alt {
        SLICE_STEP_COARSE
    } else if ctrl {
        SLICE_STEP_FINE
    } else {
        SLICE_STEP
    };
    let cmd = match key.trim_start_matches("numpad") {
        "escape" if picker_open => Map3dKeyCommand::Action(Map3dAction::CloseMapPicker),
        "escape" if help_open => Map3dKeyCommand::Action(Map3dAction::CloseHelp),
        "?" | "f1" => Map3dKeyCommand::Action(Map3dAction::ToggleHelp),
        "/" if shift => Map3dKeyCommand::Action(Map3dAction::ToggleHelp),
        "h" | "H" if !ctrl && !alt => Map3dKeyCommand::Action(Map3dAction::ToggleHelp),
        "m" | "M" if !ctrl && !alt => Map3dKeyCommand::Action(Map3dAction::ToggleMapPicker),
        "p" | "P" if ctrl => Map3dKeyCommand::Action(Map3dAction::ToggleMapPicker),
        "p" | "P" | "0" => Map3dKeyCommand::Action(Map3dAction::JumpToPlayer(game)),
        "c" | "C" if !ctrl => Map3dKeyCommand::Action(if shift {
            Map3dAction::ToggleCutBottom(game)
        } else {
            Map3dAction::ToggleCutTop(game)
        }),
        "b" | "B" if !ctrl => Map3dKeyCommand::Action(Map3dAction::ToggleCutBottom(game)),
        "t" | "T" if !ctrl && !alt => {
            Map3dKeyCommand::Action(Map3dAction::ToggleLayer(MapLayers::REGIONS))
        }
        "[" | "pagedown" if !shift => {
            Map3dKeyCommand::Action(Map3dAction::NudgeCutTop(game, -step))
        }
        "]" | "pageup" if !shift => Map3dKeyCommand::Action(Map3dAction::NudgeCutTop(game, step)),
        "{" => Map3dKeyCommand::Action(Map3dAction::NudgeCutBottom(game, -step)),
        "}" => Map3dKeyCommand::Action(Map3dAction::NudgeCutBottom(game, step)),
        "[" | "pagedown" if shift => {
            Map3dKeyCommand::Action(Map3dAction::NudgeCutBottom(game, -step))
        }
        "]" | "pageup" if shift => Map3dKeyCommand::Action(Map3dAction::NudgeCutBottom(game, step)),
        "\\" => Map3dKeyCommand::Action(Map3dAction::ResetCuts),
        "home" => Map3dKeyCommand::Action(Map3dAction::FitCamera),
        "." | "period" | "decimal" | "f" | "F" => {
            Map3dKeyCommand::Action(Map3dAction::FrameSelected(game))
        }
        "+" | "=" | "add" | "plus" => Map3dKeyCommand::ZoomFactor(0.8),
        "-" | "subtract" | "minus" => Map3dKeyCommand::ZoomFactor(1.25),
        "5" => Map3dKeyCommand::Action(Map3dAction::ToggleOrtho),
        "1" => Map3dKeyCommand::SetView(if ctrl { View::Back } else { View::Front }),
        "3" => Map3dKeyCommand::SetView(if ctrl { View::Left } else { View::Right }),
        "7" => Map3dKeyCommand::SetView(if ctrl { View::Bottom } else { View::Top }),
        _ => return None,
    };
    Some(cmd)
}

impl Desktop {
    pub(super) fn attach_map3d_input(
        el: Stateful<Div>,
        game: Game,
        scene: &Arc<MapScene>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let scroll_scene = scene.clone();
        let click_scene = scene.clone();
        let move_scene = scene.clone();
        let up_scene = scene.clone();
        el.on_hover(cx.listener(|this, is_over: &bool, _, cx| {
            if !*is_over && this.maps.map3d.hover.region.is_some() {
                this.maps.map3d.hover.region = None;
                cx.notify();
            }
        }))
        .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
            // The map picker's search is on top of the map.
            if !Self::typing(window) {
                this.map3d_handle_key_down(game, e, cx);
            }
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                this.maps.map3d.focus_in(window, cx);
                if e.click_count >= 2 {
                    this.maps.map3d.pointer.drag = None;
                    this.maps.map3d.pointer.press = None;
                    this.map3d_center_on_cursor(e.position, &click_scene);
                    cx.notify();
                    return;
                }
                let kind = drag_kind_for_modifiers(e.modifiers);
                this.maps.map3d.pointer.drag = Some((e.position, kind));
                this.maps.map3d.pointer.press = Some((e.position, false));
            }),
        )
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(|this, e: &MouseDownEvent, window, cx| {
                if this.workspaces.pan.is_some() {
                    return;
                }
                this.maps.map3d.focus_in(window, cx);
                let kind = drag_kind_for_modifiers(e.modifiers);
                this.maps.map3d.pointer.drag = Some((e.position, kind));
                this.maps.map3d.pointer.pan_hold =
                    e.modifiers.shift.then(|| (e.position, Instant::now()));
                this.maps.map3d.pointer.press = None;
                cx.stop_propagation();
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, e: &MouseUpEvent, _, cx| {
                this.map3d_handle_left_up(game, e, &up_scene, cx);
            }),
        )
        .on_mouse_up(
            MouseButton::Middle,
            cx.listener(|this, _, _, cx| {
                this.maps.map3d.pointer.drag = None;
                this.maps.map3d.pointer.pan_hold = None;
                cx.notify();
            }),
        )
        .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
            this.map3d_handle_mouse_move(e, &move_scene, cx);
        }))
        .on_scroll(cx.listener(move |this, e: &ScrollEvent, window, cx| {
            let e = &keyhints::scrolled(e, window);
            this.map3d_scroll(e, &scroll_scene);
            cx.stop_propagation();
            cx.notify();
        }))
    }

    fn map3d_handle_key_down(&mut self, game: Game, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(cmd) = map3d_key_command(
            e.keystroke.key.as_str(),
            e.keystroke.modifiers,
            self.maps.map3d.picker.open,
            self.maps.map3d.show_help,
            game,
        ) else {
            return;
        };
        match cmd {
            Map3dKeyCommand::Action(action) => self.map3d_action(action, cx),
            Map3dKeyCommand::ZoomFactor(factor) => {
                let target = game_to_view(self.maps.map3d.camera.target);
                self.maps.map3d.zoom_about(target, factor);
            }
            Map3dKeyCommand::SetView(view) => self.maps.map3d.camera.set_view(view),
        }
        self.maps.map3d.mark_moved();
        cx.stop_propagation();
        cx.notify();
    }

    fn map3d_handle_left_up(
        &mut self,
        game: Game,
        e: &MouseUpEvent,
        scene: &MapScene,
        cx: &mut Context<Self>,
    ) {
        if self.map3d_camera_drop(cx) {
            cx.notify();
            return;
        }
        let drag = self.maps.map3d.pointer.drag.take();
        self.maps.map3d.pointer.pan_hold = None;
        let press = self.maps.map3d.pointer.press.take();
        match drag {
            Some((_, MapDrag::Axis(axis, false))) => self.maps.map3d.snap_axis(axis),
            // A non-drag click selects a trigger if on an edge, otherwise clears selection.
            Some((_, MapDrag::Orbit)) if matches!(press, Some((_, false))) => {
                let picked = self.pick_map3d_region_at(e.position, scene);
                let sel = picked.map(|index| Map3dSelection::Region {
                    map_id: scene.map_id.clone(),
                    index,
                });
                self.map3d_action(Map3dAction::Select(game, sel), cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn map3d_handle_mouse_move(
        &mut self,
        e: &MouseMoveEvent,
        scene: &MapScene,
        cx: &mut Context<Self>,
    ) {
        if self.maps.map3d.pointer.camera_key.is_some() {
            if e.pressed_button.is_none() {
                self.map3d_camera_drop(cx);
                cx.notify();
            } else if self.map3d_camera_drag_move(e.position) {
                cx.notify();
            }
            return;
        }
        if self.workspaces.pan.is_some() || self.workspaces.drag.is_some() {
            self.maps.map3d.cancel_drag();
            return;
        }
        if self.maps.map3d.pointer.drag.is_some() {
            if self.map3d_drag_move(e) {
                cx.notify();
            }
            return;
        }
        if !self.maps.map3d.display.layers.has(MapLayers::REGIONS)
            || self.maps.map3d.hover.pin.is_some()
            || self.maps.map3d.picker.open
            || self.maps.map3d.show_help
        {
            if self.maps.map3d.hover.region.take().is_some() {
                cx.notify();
            }
            return;
        }
        let b = *self.maps.map3d.bounds.borrow();
        let next = self.pick_map3d_region_at(e.position, scene).map(|idx| {
            let local_x = f32::from(e.position.x - b.origin.x);
            let local_y = f32::from(e.position.y - b.origin.y);
            (idx, point(px(local_x), px(local_y)))
        });
        if self.maps.map3d.hover.region != next {
            self.maps.map3d.hover.region = next;
            cx.notify();
        }
    }

    fn pick_map3d_region_at(&self, position: Point<Pixels>, scene: &MapScene) -> Option<usize> {
        if !self.maps.map3d.display.layers.has(MapLayers::REGIONS) {
            return None;
        }
        let b = *self.maps.map3d.bounds.borrow();
        let w = f32::from(b.size.width);
        let h = f32::from(b.size.height);
        if w <= 16.0 || h <= 16.0 {
            return None;
        }
        let vp = self.maps.map3d.camera.view_proj(w / h);
        let lx = f32::from(position.x - b.origin.x);
        let ly = f32::from(position.y - b.origin.y);
        scene.pick_region_edge(vp, [w, h], [lx, ly], 9.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Game, Map3dAction, Map3dKeyCommand, MapLayers, SLICE_STEP, SLICE_STEP_COARSE,
        SLICE_STEP_FINE, View, gpui, map3d_key_command,
    };

    const PLAIN: gpui::Modifiers = gpui::Modifiers {
        control: false,
        alt: false,
        shift: false,
        platform: false,
        function: false,
    };
    const CTRL: gpui::Modifiers = gpui::Modifiers {
        control: true,
        ..PLAIN
    };
    const SHIFT: gpui::Modifiers = gpui::Modifiers {
        shift: true,
        ..PLAIN
    };
    const ALT: gpui::Modifiers = gpui::Modifiers { alt: true, ..PLAIN };

    /// A key pressed with no overlay open.
    fn press(key: &str, modifiers: gpui::Modifiers) -> Option<Map3dKeyCommand> {
        map3d_key_command(key, modifiers, false, false, Game::EldenRing)
    }

    fn action(action: Map3dAction) -> Option<Map3dKeyCommand> {
        Some(Map3dKeyCommand::Action(action))
    }

    #[test]
    fn escape_closes_the_open_overlay_and_is_otherwise_left_alone() {
        let escape =
            |picker, help| map3d_key_command("escape", PLAIN, picker, help, Game::DarkSouls1);
        assert_eq!(escape(true, false), action(Map3dAction::CloseMapPicker));
        assert_eq!(escape(false, true), action(Map3dAction::CloseHelp));
        assert_eq!(escape(false, false), None);
    }

    #[test]
    fn brackets_move_cuts_by_the_step_their_modifier_picks() {
        let game = Game::EldenRing;
        let top = |step| action(Map3dAction::NudgeCutTop(game, step));
        assert_eq!(press("]", PLAIN), top(SLICE_STEP));
        assert_eq!(press("]", CTRL), top(SLICE_STEP_FINE));
        assert_eq!(press("]", ALT), top(SLICE_STEP_COARSE));
        assert_eq!(press("pagedown", PLAIN), top(-SLICE_STEP));
        // Shift moves the floor, whether or not the layout reports a brace.
        let floor = action(Map3dAction::NudgeCutBottom(game, -SLICE_STEP));
        assert_eq!(press("[", SHIFT), floor);
        assert_eq!(press("{", SHIFT), floor);
    }

    #[test]
    fn letters_and_numpad_follow_their_modifiers() {
        let game = Game::EldenRing;
        assert_eq!(
            press("t", PLAIN),
            action(Map3dAction::ToggleLayer(MapLayers::REGIONS))
        );
        assert_eq!(
            press("numpad1", CTRL),
            Some(Map3dKeyCommand::SetView(View::Back))
        );
        assert_eq!(press("p", PLAIN), action(Map3dAction::JumpToPlayer(game)));
        assert_eq!(press("p", CTRL), action(Map3dAction::ToggleMapPicker));
        assert_eq!(press("c", PLAIN), action(Map3dAction::ToggleCutTop(game)));
        assert_eq!(
            press("c", SHIFT),
            action(Map3dAction::ToggleCutBottom(game))
        );
        assert_eq!(press("c", CTRL), None);
    }
}
