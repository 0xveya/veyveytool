//! What the 3D view does besides moving the camera with the pointer: Blender's numpad
//! views, and Shift+right-click places the stand-in player like the 3D cursor.
use super::*;
use veyveytool_inspector::model::View;

impl Desktop {
    /// Lets the keyboard drive the camera, and the pointer move the player.
    pub(super) fn viewer_input(surface: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        surface
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    this.inspector.view3d.stage.focus_in(window, cx);
                    if e.modifiers.shift {
                        this.place_player(e.position);
                        this.inspector.view3d.placing = true;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.inspector.view3d.placing = false;
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                let view = &mut this.inspector.view3d;
                view.placing &= e.pressed_button.is_some();
                if view.placing {
                    view.stage.touch();
                    this.place_player(e.position);
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                if !Self::typing(window)
                    && this.view3d_key(&e.keystroke.key, e.keystroke.modifiers.control)
                {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
    }

    /// Blender's numpad keys (the digit row works too): 1/3/7 front, right,
    /// top (Ctrl for the opposite side), 5 perspective/ortho, 0 the view from
    /// the stand-in player, 4/6/8/2 orbit, +/- zoom, Home and . frame.
    fn view3d_key(&mut self, key: &str, ctrl: bool) -> bool {
        let shown = self.inspector.view3d.view_of.and_then(|k| {
            match self.inspector.view3d.models.get(&k) {
                Some(Load::Ready(m)) => Some(m.clone()),
                _ => None,
            }
        });
        let Some((title, _)) = self.inspector.view3d.view_of else {
            return false;
        };
        let (stand, angle) = {
            let player = &self.inspector.encounters[title].player;
            (player.distance, player.angle)
        };
        let stage = &mut self.inspector.view3d.stage;
        let step = 15f32.to_radians();
        match key.trim_start_matches("numpad") {
            "1" => stage
                .camera
                .set_view(if ctrl { View::Back } else { View::Front }),
            "3" => stage
                .camera
                .set_view(if ctrl { View::Left } else { View::Right }),
            "7" => stage
                .camera
                .set_view(if ctrl { View::Bottom } else { View::Top }),
            "5" => stage.camera.ortho = !stage.camera.ortho,
            "4" => stage.camera.yaw += step,
            "6" => stage.camera.yaw -= step,
            "8" => stage.camera.orbit(0.0, step.to_degrees() * 1.745),
            "2" => stage.camera.orbit(0.0, -step.to_degrees() * 1.745),
            "+" | "=" | "plus" => stage.camera.zoom(1.0),
            "-" | "minus" => stage.camera.zoom(-1.0),
            "0" => {
                let feet = model::player_position(stand, angle);
                let height = shown
                    .map(|m| m.rig.bounds(&stage.overlay.masks).1.y)
                    .unwrap_or(2.0);
                stage
                    .camera
                    .look_from(feet + Vec3::Y * 1.6, Vec3::Y * (height * 0.5));
            }
            "home" | "." | "period" | "decimal" => match shown {
                Some(m) => stage.frame(&m),
                None => return false,
            },
            _ => return false,
        }
        stage.touch();
        true
    }

    /// Move the stand-in player to the ground point under the cursor.
    fn place_player(&mut self, at: Point<Pixels>) {
        let v = &self.inspector.view3d;
        let b = v.stage.bounds();
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        if w < 1.0 || h < 1.0 {
            return;
        }
        let x = f32::from(at.x - b.origin.x);
        let y = f32::from(at.y - b.origin.y);
        if let Some(p) = v.stage.camera.shown_in(w, h).ground_point(x, y, w, h)
            && let Some((title, _)) = v.view_of
        {
            let (d, a) = model::player_polar(p);
            let player = &mut self.inspector.encounters[title].player;
            player.distance = (d * 10.0).round() / 10.0;
            player.angle = a.round();
        }
    }
}
