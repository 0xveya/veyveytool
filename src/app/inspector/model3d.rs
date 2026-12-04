//! The "3D model" pane: the selected enemy's FLVER model posed by the
//! selected animation at the timeline's playhead, rendered on the CPU by
//! `veyveytool-viewport`. Drag to orbit, right-drag to pan, scroll to zoom.
//! Distance rings and a player marker at the "You stand at" distance (shared
//! with the fight overview) show whether an attack reaches you.
use super::*;
use std::cell::RefCell;
use std::rc::Rc;
use veyveytool_inspector::model::{Animation, Camera, Model, Overlay, Renderer, root_motion};

pub(in crate::app) struct View3d {
    models: HashMap<(Title, u32), Load<Arc<Model>>>,
    anims: HashMap<(Title, u32, u64), Option<Arc<Animation>>>,
    renderer: Rc<RefCell<Renderer>>,
    last_image: Rc<RefCell<Option<Arc<RenderImage>>>>,
    camera: Camera,
    view_of: Option<(Title, u32)>,
    pub(super) overlay: Overlay,
    drag: Option<(Point<Pixels>, MouseButton)>,
    height: f32,
    /// Where the viewport was last painted (window coordinates).
    bounds: Rc<RefCell<Bounds<Pixels>>>,
}

impl Default for View3d {
    fn default() -> Self {
        Self {
            models: HashMap::new(),
            anims: HashMap::new(),
            renderer: Rc::new(RefCell::new(Renderer::new(640, 480))),
            last_image: Rc::new(RefCell::new(None)),
            camera: Camera::fit((Default::default(), Default::default())),
            view_of: None,
            overlay: Overlay {
                player: Some((3.0, 0.0)),
                ..Overlay::default()
            },
            drag: None,
            height: 400.,
            bounds: Rc::new(RefCell::new(Bounds::default())),
        }
    }
}

#[derive(Clone, Debug)]
pub(in crate::app) enum View3dAction {
    Skeleton(bool),
    Textures(bool),
    Rings(bool),
    Mask(u8, bool),
    ResetCamera,
}

impl Desktop {
    fn ensure_model(&mut self, title: Title, chr: u32, cx: &mut Context<Self>) {
        if self.inspector.view3d.models.contains_key(&(title, chr)) {
            return;
        }
        let Some(Load::Ready(catalog)) = self.inspector.catalogs.get(&title) else {
            return;
        };
        let catalog = catalog.clone();
        self.inspector
            .view3d
            .models
            .insert((title, chr), Load::Loading);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { catalog.model(chr) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.inspector.view3d.models.insert(
                    (title, chr),
                    match result {
                        Ok(m) => Load::Ready(Arc::new(m)),
                        Err(e) => Load::Failed(format!("{e:#}")),
                    },
                );
                cx.notify();
            });
        })
        .detach();
    }

    fn animation_3d(
        &mut self,
        title: Title,
        chr: u32,
        model: &Model,
        id: u64,
    ) -> Option<Arc<Animation>> {
        self.inspector
            .view3d
            .anims
            .entry((title, chr, id))
            .or_insert_with(|| model.animation(id).ok().flatten().map(Arc::new))
            .clone()
    }

    /// Move the stand-in player to the ground point under the cursor.
    fn place_player(&mut self, at: Point<Pixels>) {
        let v = &self.inspector.view3d;
        let b = *v.bounds.borrow();
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        if w < 1.0 || h < 1.0 {
            return;
        }
        let x = f32::from(at.x - b.origin.x);
        let y = f32::from(at.y - b.origin.y);
        if let Some(p) = v.camera.ground_point(x, y, w, h) {
            let (d, a) = veyveytool_inspector::model::player_polar(p);
            self.inspector.stand = (d * 10.0).round() / 10.0;
            self.inspector.angle = a.round();
        }
    }

    pub(super) fn view3d_action(&mut self, action: View3dAction) {
        let v = &mut self.inspector.view3d;
        match action {
            View3dAction::Skeleton(on) => v.overlay.skeleton = on,
            View3dAction::Textures(on) => v.overlay.textures = on,
            View3dAction::Rings(on) => {
                v.overlay.rings = if on {
                    vec![2.0, 4.0, 6.0, 8.0]
                } else {
                    Vec::new()
                }
            }
            View3dAction::Mask(m, on) => {
                v.overlay.masks.retain(|x| *x != m);
                if on {
                    v.overlay.masks.push(m);
                }
            }
            View3dAction::ResetCamera => v.view_of = None,
        }
    }

    pub(super) fn model_view(
        &mut self,
        title: Title,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(placeholder) = self.placeholder(title) {
            return placeholder;
        }
        let Some(data) = self.current(title) else {
            return div().into_any_element();
        };
        let chr = data.enemy.chr;
        self.ensure_model(title, chr, cx);
        let model = match self.inspector.view3d.models.get(&(title, chr)) {
            Some(Load::Ready(m)) => m.clone(),
            Some(Load::Failed(e)) => {
                return column()
                    .p_4()
                    .child(muted(format!("No 3D model: {e}")))
                    .into_any_element();
            }
            _ => {
                return column()
                    .p_4()
                    .child(muted(format!("Loading the c{chr:04} model…")))
                    .into_any_element();
            }
        };
        if self.inspector.view3d.view_of != Some((title, chr)) {
            let masks = model.rig.default_masks();
            self.inspector.view3d.camera = Camera::fit(model.rig.bounds(&masks));
            self.inspector.view3d.overlay.masks = masks;
            self.inspector.view3d.view_of = Some((title, chr));
        }
        // The selected animation, or the idle pose (animation 0) without one.
        let selected = self.inspector.animation;
        let anim_id = selected.filter(|id| model.has_animation(*id)).or_else(|| {
            selected
                .is_none()
                .then_some(0)
                .filter(|id| model.has_animation(*id))
        });
        let anim = anim_id.and_then(|id| self.animation_3d(title, chr, &model, id));
        let length = data
            .tae
            .as_ref()
            .and_then(|t| selected.and_then(|id| t.animations.iter().find(|a| a.id == id)))
            .map(|a| a.active_length(t_flavor(&data)))
            .or(anim.as_ref().map(|a| a.duration))
            .unwrap_or(1.0)
            .max(0.1);
        if selected.is_some() {
            self.tick_playback(length, window);
        }
        let time = match &anim {
            Some(a) if selected.is_some() => self.inspector.playhead.min(a.duration),
            _ => 0.0,
        };
        let stand = self.inspector.stand;
        let angle = self.inspector.angle;
        let v = &mut self.inspector.view3d;
        v.overlay.player = Some((stand, angle));
        v.overlay.background = hex3(SURFACE);
        v.overlay.line = hex3(0x3a3f4a);
        v.overlay.accent = hex3(self.appearance.accent());
        let renderer = v.renderer.clone();
        let last = v.last_image.clone();
        let painted = v.bounds.clone();
        let camera = v.camera;
        let overlay = v.overlay.clone();
        let paint_model = model.clone();
        let paint_anim = anim.clone();
        let viewport = canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, window, _| {
                *painted.borrow_mut() = bounds;
                let scale = window.scale_factor();
                let w = (f32::from(bounds.size.width) * scale).min(1600.) as usize;
                let h = (f32::from(bounds.size.height) * scale).min(1200.) as usize;
                if w < 16 || h < 16 {
                    return;
                }
                let mut r = renderer.borrow_mut();
                r.resize(w, h);
                let bones = paint_model.rig.bones_at(paint_anim.as_deref(), time);
                let root = root_motion(paint_anim.as_deref(), time);
                r.draw(&paint_model.rig, &bones, root, &camera, &overlay);
                let Some(buffer) =
                    image::RgbaImage::from_raw(r.width as u32, r.height as u32, r.color.clone())
                else {
                    return;
                };
                let frame = image::Frame::new(buffer);
                let image = Arc::new(RenderImage::new(vec![frame]));
                if let Some(old) = last.borrow_mut().replace(image.clone()) {
                    let _ = window.drop_image(old);
                }
                let _ = window.paint_image(bounds, bounds, Corners::default(), image, 0, false);
            },
        )
        .size_full();
        let surface = div()
            .id(SharedString::from(format!("model3d-{title:?}")))
            .flex_1()
            .min_h_0()
            .relative()
            .cursor_grab()
            .child(viewport)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    if e.modifiers.shift {
                        this.place_player(e.position);
                        this.inspector.view3d.drag = Some((e.position, MouseButton::Middle));
                        cx.notify();
                        return;
                    }
                    this.inspector.view3d.drag = Some((e.position, MouseButton::Left));
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &MouseDownEvent, _, _| {
                    this.inspector.view3d.drag = Some((e.position, MouseButton::Right));
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.inspector.view3d.drag = None),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.inspector.view3d.drag = None),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                let v = &mut this.inspector.view3d;
                let Some((from, button)) = v.drag else {
                    return;
                };
                if e.pressed_button.is_none() {
                    v.drag = None;
                    return;
                }
                let dx = f32::from(e.position.x - from.x);
                let dy = f32::from(e.position.y - from.y);
                match button {
                    MouseButton::Right => v.camera.pan(dx, dy, v.height),
                    MouseButton::Middle => {
                        v.drag = Some((e.position, button));
                        this.place_player(e.position);
                        cx.notify();
                        return;
                    }
                    _ => v.camera.orbit(dx, dy),
                }
                v.drag = Some((e.position, button));
                cx.notify();
            }))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                let dy = f32::from(e.delta.pixel_delta(px(16.)).y);
                this.inspector.view3d.camera.zoom(dy / 40.);
                cx.notify();
            }));
        let v = &self.inspector.view3d;
        let masks = model.rig.masks();
        let mut controls = row()
            .flex_shrink_0()
            .flex_wrap()
            .gap_1()
            .p_1()
            .border_b_1()
            .border_color(rgb(DIVIDER))
            .child(
                muted(match (anim_id, &anim) {
                    (Some(id), Some(_)) => format!("a{id}"),
                    (Some(id), None) => format!("a{id} (no data)"),
                    (None, _) if selected.is_some() => "no animation file".to_owned(),
                    _ => "bind pose".to_owned(),
                })
                .text_size(px(11.))
                .px_1(),
            )
            .child(
                self.chip(
                    "m3d-stand-less",
                    "−",
                    InspectorAction::Stand(stand - 0.5),
                    false,
                    cx,
                )
                .xsmall(),
            )
            .child(muted(format!("You {stand:.1} m · {angle:.0}°")).text_size(px(11.)))
            .child(
                self.chip(
                    "m3d-stand-more",
                    "+",
                    InspectorAction::Stand(stand + 0.5),
                    false,
                    cx,
                )
                .xsmall(),
            )
            .child(
                self.chip(
                    "m3d-rings",
                    "Rings",
                    InspectorAction::View3d(View3dAction::Rings(v.overlay.rings.is_empty())),
                    !v.overlay.rings.is_empty(),
                    cx,
                )
                .xsmall(),
            )
            .children(
                [
                    (0.0, "Front"),
                    (90.0, "Right"),
                    (180.0, "Behind"),
                    (270.0, "Left"),
                ]
                .map(|(a, name)| {
                    self.chip(
                        format!("m3d-angle-{name}"),
                        name,
                        InspectorAction::StandAngle(a),
                        (angle - a).abs() < 1.0,
                        cx,
                    )
                    .xsmall()
                }),
            )
            .child(
                self.chip(
                    "m3d-textures",
                    "Textures",
                    InspectorAction::View3d(View3dAction::Textures(!v.overlay.textures)),
                    v.overlay.textures,
                    cx,
                )
                .xsmall(),
            )
            .child(
                self.chip(
                    "m3d-skeleton",
                    "Bones",
                    InspectorAction::View3d(View3dAction::Skeleton(!v.overlay.skeleton)),
                    v.overlay.skeleton,
                    cx,
                )
                .xsmall(),
            )
            .child(
                self.chip(
                    "m3d-reset",
                    "Reset view",
                    InspectorAction::View3d(View3dAction::ResetCamera),
                    false,
                    cx,
                )
                .xsmall(),
            );
        for m in masks {
            let on = v.overlay.masks.contains(&m);
            controls = controls.child(
                self.chip(
                    format!("m3d-mask-{m}"),
                    format!("#{m:02}"),
                    InspectorAction::View3d(View3dAction::Mask(m, !on)),
                    on,
                    cx,
                )
                .xsmall(),
            );
        }
        let notes = model.notes.clone();
        column()
            .size_full()
            .child(controls)
            .child(surface)
            .children(
                notes
                    .into_iter()
                    .map(|n| muted(n).text_size(px(10.)).px_2().flex_shrink_0()),
            )
            .into_any_element()
    }
}

fn hex3(c: u32) -> [u8; 3] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

fn t_flavor(data: &EnemyData) -> Flavor {
    data.tae.as_ref().map(|t| t.flavor).unwrap_or(Flavor::Ds3)
}
