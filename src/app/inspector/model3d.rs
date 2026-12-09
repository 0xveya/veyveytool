//! The "3D model" pane: the selected enemy's FLVER model posed by the
//! selected animation at the timeline's playhead, rendered on the CPU by
//! `veyveytool-viewport`, with Blender's navigation: middle- (or left-) drag
//! orbits, Shift pans, Ctrl zooms, the wheel zooms, numpad views, and
//! Shift+right-click places the stand-in player like the 3D cursor.
//! Distance rings and a player marker at the "You stand at" distance (shared
//! with the fight overview) show whether an attack reaches you.
use super::*;
use std::cell::RefCell;
use std::rc::Rc;
mod frames;

const MAX_FRAME: [f32; 2] = [2560.0, 1600.0];

use veyveytool_inspector::model::{Animation, Camera, Model, Overlay, TextureQuality, root_motion};

pub(in crate::app) struct View3d {
    quality: TextureQuality,
    settings_loaded: bool,
    settings_loading: bool,
    models: HashMap<(Title, u32), Load<Arc<Model>>>,
    anims: HashMap<(Title, u32, u64), Load<Option<Arc<Animation>>>>,
    frames: Rc<frames::Pipeline>,
    presentation: Rc<RefCell<frames::Presentation>>,
    camera: Camera,
    view_of: Option<(Title, u32)>,
    pub(super) overlay: Overlay,
    drag: Option<(Point<Pixels>, Drag)>,
    focus: Option<FocusHandle>,
    show_hitboxes: bool,
    /// Keep the enemy in frame while attacks move it.
    follow: bool,
    /// Where the viewport was last painted (window coordinates).
    bounds: Rc<RefCell<Bounds<Pixels>>>,
}

impl Default for View3d {
    fn default() -> Self {
        Self {
            quality: TextureQuality::default(),
            settings_loaded: false,
            settings_loading: false,
            models: HashMap::new(),
            anims: HashMap::new(),
            frames: Rc::new(frames::Pipeline::default()),
            presentation: Rc::new(RefCell::new(frames::Presentation::default())),
            camera: Camera::fit((Default::default(), Default::default())),
            view_of: None,
            overlay: Overlay {
                player: Some((3.0, 0.0)),
                ..Overlay::default()
            },
            drag: None,
            focus: None,
            show_hitboxes: true,
            follow: true,
            bounds: Rc::new(RefCell::new(Bounds::default())),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drag {
    Navigate,
    Place,
}

impl View3d {
    fn focus_in(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(f) = &self.focus {
            window.focus(f, cx);
        }
    }

    fn zoom_at(&mut self, steps: f32, at: Point<Pixels>) {
        let b = *self.bounds.borrow();
        self.camera.zoom_at(
            steps,
            f32::from(at.x - b.origin.x),
            f32::from(at.y - b.origin.y),
            f32::from(b.size.width),
            f32::from(b.size.height),
        );
    }

    /// Frame the model (Blender's Home / numpad period).
    fn frame(&mut self, model: &Model) {
        let fit = Camera::fit(model.rig.bounds(&self.overlay.masks));
        self.camera = Camera {
            ortho: self.camera.ortho,
            ..fit
        };
    }
}

#[derive(Clone, Debug)]
pub(in crate::app) enum View3dAction {
    Skeleton(bool),
    Textures(bool),
    Quality(TextureQuality),
    Hitboxes(bool),
    Effects(bool),
    Follow(bool),
    Rings(bool),
    Mask(u8, bool),
    ResetCamera,
}

impl Desktop {
    fn ensure_viewer_settings(&mut self, cx: &mut Context<Self>) {
        let v = &mut self.inspector.view3d;
        if v.settings_loaded || v.settings_loading {
            return;
        }
        v.settings_loading = true;
        let generation = self.inspector.generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async { config::load::<serde_json::Value>("viewer.toml") })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.inspector.generation != generation { return; }
                let v = &mut this.inspector.view3d;
                v.settings_loaded = true;
                v.settings_loading = false;
                match result {
                    Ok(value) => {
                        v.quality = TextureQuality::ALL
                            .into_iter()
                            .find(|q| Some(q.label()) == value["texture_quality"].as_str())
                            .unwrap_or_default();
                    }
                    Err(e) => this.status = format!("Load viewer settings: {e:#}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn ensure_model(&mut self, title: Title, chr: u32, cx: &mut Context<Self>) {
        if self.inspector.view3d.models.contains_key(&(title, chr)) {
            return;
        }
        let Some(Load::Ready(catalog)) = self.inspector.catalogs.get(&title) else {
            return;
        };
        let catalog = catalog.clone();
        let quality = self.inspector.view3d.quality;
        let source = catalog.clone();
        self.inspector
            .view3d
            .models
            .insert((title, chr), Load::Loading);
        let generation = self.inspector.generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { catalog.model_with_quality(chr, quality) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.inspector.generation != generation
                    || this.inspector.view3d.quality != quality
                    || !matches!(this.inspector.catalogs.get(&title), Some(Load::Ready(current)) if Arc::ptr_eq(current, &source))
                {
                    return;
                }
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
        model: &Arc<Model>,
        id: u64,
        cx: &mut Context<Self>,
    ) -> Option<Arc<Animation>> {
        let key = (title, chr, id);
        if let Some(state) = self.inspector.view3d.anims.get(&key) {
            return match state {
                Load::Ready(animation) => animation.clone(),
                _ => None,
            };
        }
        self.inspector.view3d.anims.insert(key, Load::Loading);
        let model = model.clone();
        let source = model.clone();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move {
                model.animation(id).map(|a| a.map(Arc::new))
            }).await;
            let _ = this.update(cx, |this, cx| {
                if !matches!(this.inspector.view3d.models.get(&(title, chr)), Some(Load::Ready(current)) if Arc::ptr_eq(current, &source)) {
                    return;
                }
                this.inspector.view3d.anims.insert(key, match result {
                    Ok(a) => Load::Ready(a), Err(e) => Load::Failed(format!("{e:#}")),
                });
                cx.notify();
            });
        }).detach();
        None
    }

    /// Blender's numpad keys (the digit row works too): 1/3/7 front, right,
    /// top (Ctrl for the opposite side), 5 perspective/ortho, 0 the view from
    /// the stand-in player, 4/6/8/2 orbit, +/- zoom, Home and . frame.
    fn view3d_key(&mut self, key: &str, ctrl: bool) -> bool {
        use veyveytool_inspector::model::View;
        let model = self.inspector.view3d.view_of.and_then(|k| {
            match self.inspector.view3d.models.get(&k) {
                Some(Load::Ready(m)) => Some(m.clone()),
                _ => None,
            }
        });
        let stand = self.inspector.stand;
        let angle = self.inspector.angle;
        let v = &mut self.inspector.view3d;
        let step = 15f32.to_radians();
        match key.trim_start_matches("numpad") {
            "1" => v
                .camera
                .set_view(if ctrl { View::Back } else { View::Front }),
            "3" => v
                .camera
                .set_view(if ctrl { View::Left } else { View::Right }),
            "7" => v
                .camera
                .set_view(if ctrl { View::Bottom } else { View::Top }),
            "5" => v.camera.ortho = !v.camera.ortho,
            "4" => v.camera.yaw += step,
            "6" => v.camera.yaw -= step,
            "8" => v.camera.orbit(0.0, step.to_degrees() * 1.745),
            "2" => v.camera.orbit(0.0, -step.to_degrees() * 1.745),
            "+" | "=" | "plus" => v.camera.zoom(1.0),
            "-" | "minus" => v.camera.zoom(-1.0),
            "0" => {
                let feet = veyveytool_inspector::model::player_position(stand, angle);
                let height = model
                    .map(|m| m.rig.bounds(&v.overlay.masks).1.y)
                    .unwrap_or(2.0);
                v.camera.look_from(
                    feet + veyveytool_inspector::model::Vec3::Y * 1.6,
                    veyveytool_inspector::model::Vec3::Y * (height * 0.5),
                );
            }
            "home" | "." | "period" | "decimal" => match model {
                Some(m) => v.frame(&m),
                None => return false,
            },
            _ => return false,
        }
        true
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

    pub(super) fn view3d_action(&mut self, action: View3dAction, cx: &mut Context<Self>) {
        let v = &mut self.inspector.view3d;
        match action {
            View3dAction::Skeleton(on) => v.overlay.skeleton = on,
            View3dAction::Textures(on) => v.overlay.textures = on,
            View3dAction::Quality(quality) => {
                v.quality = quality;
                v.models.clear();
                v.anims.clear();
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            config::save(
                                "viewer.toml",
                                &serde_json::json!({"texture_quality": quality.label()}),
                            )
                        })
                        .await;
                    if let Err(e) = result {
                        let _ = this.update(cx, |this, cx| {
                            this.status = format!("Save viewer settings: {e:#}");
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            View3dAction::Hitboxes(on) => v.show_hitboxes = on,
            View3dAction::Effects(on) => v.overlay.effects = on,
            View3dAction::Follow(on) => v.follow = on,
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
        self.ensure_viewer_settings(cx);
        if !self.inspector.view3d.settings_loaded {
            return muted("Loading viewer settings…").into_any_element();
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
            let masks = model.default_masks.clone();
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
        let anim = anim_id.and_then(|id| self.animation_3d(title, chr, &model, id, cx));
        let length = data
            .tae
            .as_ref()
            .and_then(|t| selected.and_then(|id| t.animations.iter().find(|a| a.id == id)))
            .map(|a| a.active_length(t_flavor(&data)))
            // Dark Souls II TAEs carry no event times yet: use the clip.
            .filter(|l| *l > 0.2)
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
        // Hitboxes active at the playhead: attacks, projectiles and common
        // behaviors (TAE events -> BehaviorParam -> AtkParam / BulletParam).
        let mut hitboxes = Vec::new();
        let mut hit_label = None;
        if self.inspector.view3d.show_hitboxes {
            let events = data
                .tae
                .as_ref()
                .and_then(|t| anim_id.and_then(|id| t.animations.iter().find(|a| a.id == id)))
                .map(|a| a.events.clone())
                .unwrap_or_default();
            let (shapes, labels) =
                model.active_hits_for(&events, time, data.enemy.behavior_variation);
            hitboxes = shapes;
            if !labels.is_empty() {
                hit_label = Some(labels.join(" · "));
            }
        }
        let stand = self.inspector.stand;
        let angle = self.inspector.angle;
        let v = &mut self.inspector.view3d;
        v.overlay.hitboxes = hitboxes;
        v.overlay.player = Some((stand, angle));
        v.overlay.background = hex3(SURFACE);
        v.overlay.line = hex3(0x3a3f4a);
        v.overlay.accent = hex3(self.appearance.accent());
        let frames = v.frames.clone();
        let presentation = v.presentation.clone();
        let painted = v.bounds.clone();
        let camera = v.camera;
        let follow = v.follow;
        let overlay = v.overlay.clone();
        // Root motion of the chain's earlier attacks, so combos travel.
        let chain = self.inspector.chain.clone();
        let mut chain_root = veyveytool_inspector::model::Mat4::IDENTITY;
        let mut rest = model.rig.rest_focus(anim.as_deref());
        for (i, id) in chain.into_iter().enumerate() {
            if let Some(a) = self.animation_3d(title, chr, &model, id, cx) {
                if i == 0 {
                    rest = model.rig.rest_focus(Some(&a));
                }
                chain_root *= root_motion(Some(&a), a.duration);
            }
        }
        let interactive = self.inspector.playing.is_some() || self.inspector.view3d.drag.is_some();
        let paint_model = model.clone();
        let paint_anim = anim.clone();
        let viewport = canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, window, _| {
                *painted.borrow_mut() = bounds;
                let scale = window.scale_factor();
                let (fw, fh) = (
                    f32::from(bounds.size.width) * scale,
                    f32::from(bounds.size.height) * scale,
                );
                let shrink = (MAX_FRAME[0] / fw).min(MAX_FRAME[1] / fh).min(1.0);
                let size = [(fw * shrink) as usize, (fh * shrink) as usize];
                if size[0] < 16 || size[1] < 16 {
                    return;
                }
                let key = frames::Key {
                    scene: Arc::as_ptr(&paint_model) as usize,
                    animation: paint_anim.as_ref().map_or(0, |a| Arc::as_ptr(a) as usize),
                    time,
                    root: chain_root,
                    rest,
                    camera,
                    overlay: overlay.clone(),
                    follow,
                    size,
                    interactive,
                };
                let mut shown = presentation.borrow_mut();
                if shown.scene != Some(key.scene) {
                    if let Some(old) = shown.image.take() {
                        let _ = window.drop_image(old);
                    }
                    shown.scene = Some(key.scene);
                }
                if shown.submitted.as_ref() != Some(&key) {
                    frames.submit(frames::Request {
                        key: key.clone(),
                        model: paint_model.clone(),
                        animation: paint_anim.clone(),
                        requested: std::time::Instant::now(),
                    });
                    shown.submitted = Some(key.clone());
                }
                if let Some(frame) = frames.take().filter(|f| f.key.scene == key.scene)
                    && let Some(buffer) =
                        image::RgbaImage::from_raw(frame.size[0], frame.size[1], frame.pixels)
                {
                    let image = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
                    if let Some(old) = shown.image.replace(image) {
                        let _ = window.drop_image(old);
                    }
                    shown.presented();
                    if std::env::var_os("VEYVEYTOOL_3D_TIMING").is_some() {
                        eprintln!(
                            "3d {}x{} queue {:.1} ms render {:.1} ms submit-age {:.1} ms",
                            frame.size[0],
                            frame.size[1],
                            frame.queued.as_secs_f64() * 1000.0,
                            frame.rendered.as_secs_f64() * 1000.0,
                            frame.requested.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                }
                if let Some(image) = &shown.image {
                    let _ = window.paint_image(
                        bounds,
                        bounds,
                        Corners::default(),
                        image.clone(),
                        0,
                        false,
                    );
                }
                if frames.busy() {
                    window.request_animation_frame();
                }
            },
        )
        .size_full();
        let focus = self
            .inspector
            .view3d
            .focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        let surface = div()
            .id(SharedString::from(format!("model3d-{title:?}")))
            .flex_1()
            .min_h_0()
            .relative()
            .cursor_grab()
            .child(viewport)
            .child(
                muted(format!(
                    "{:.0} FPS",
                    self.inspector.view3d.presentation.borrow().fps()
                ))
                .text_size(px(10.))
                .absolute()
                .top_2()
                .right_2(),
            )
            .children(
                self.inspector
                    .view3d
                    .frames
                    .error
                    .clone()
                    .map(|e| muted(e).absolute().bottom_2().left_2()),
            )
            .track_focus(&focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    this.inspector.view3d.focus_in(window, cx);
                    this.inspector.view3d.drag = Some((e.position, Drag::Navigate));
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    this.inspector.view3d.focus_in(window, cx);
                    this.inspector.view3d.drag = Some((e.position, Drag::Navigate));
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    this.inspector.view3d.focus_in(window, cx);
                    // Shift+right-click places the player, like Blender's 3D cursor.
                    if e.modifiers.shift {
                        this.place_player(e.position);
                        this.inspector.view3d.drag = Some((e.position, Drag::Place));
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.inspector.view3d.drag = None;
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.inspector.view3d.drag = None;
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.inspector.view3d.drag = None;
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                let v = &mut this.inspector.view3d;
                let Some((from, kind)) = v.drag else {
                    return;
                };
                if e.pressed_button.is_none() {
                    v.drag = None;
                    return;
                }
                let dx = f32::from(e.position.x - from.x);
                let dy = f32::from(e.position.y - from.y);
                v.drag = Some((e.position, kind));
                match kind {
                    Drag::Place => {
                        this.place_player(e.position);
                    }
                    // Blender: drag orbits, Shift pans, Ctrl zooms.
                    Drag::Navigate if e.modifiers.shift => {
                        v.camera
                            .pan(dx, dy, f32::from(v.bounds.borrow().size.height))
                    }
                    Drag::Navigate if e.modifiers.control => v.zoom_at(-dy / 20., e.position),
                    Drag::Navigate => v.camera.orbit(dx, dy),
                }
                cx.notify();
            }))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                let d = e.delta.pixel_delta(px(16.));
                let (dx, dy) = (f32::from(d.x), f32::from(d.y));
                let v = &mut this.inspector.view3d;
                if e.modifiers.control {
                    v.zoom_at(dy / 40., e.position);
                } else if e.modifiers.shift {
                    v.camera
                        .pan(dx, dy, f32::from(v.bounds.borrow().size.height));
                } else if e.delta.precise() {
                    v.camera.orbit(dx * 0.35, dy * 0.35);
                } else {
                    v.zoom_at(dy / 40., e.position);
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .on_pinch(cx.listener(|this, e: &PinchEvent, _, cx| {
                this.inspector.view3d.zoom_at(e.delta * 10.0, e.position);
                cx.stop_propagation();
                cx.notify();
            }))
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, _, cx| {
                if this.view3d_key(&e.keystroke.key, e.keystroke.modifiers.control) {
                    cx.stop_propagation();
                    cx.notify();
                }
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
                label(match selected {
                    Some(id) => self.attack_label(self.context().game, &data, id),
                    None => "Idle".into(),
                })
                .text_size(px(12.))
                .truncate()
                .max_w(px(180.)),
            )
            .child(
                muted(match (anim_id, &anim) {
                    (Some(id), Some(_)) => format!("a{id}"),
                    (Some(id), None) => format!("a{id} (no data)"),
                    (None, _) if selected.is_some() => "no animation file".to_owned(),
                    _ => "bind pose".to_owned(),
                })
                .text_size(px(10.))
                .px_1(),
            )
            .children(hit_label.map(|t| muted(t).text_size(px(11.)).text_color(rgb(NO))))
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
            .child(muted(format!("Player {stand:.1} m · {angle:.0}°")).text_size(px(11.)))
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
                    "m3d-hitboxes",
                    "Hitboxes",
                    InspectorAction::View3d(View3dAction::Hitboxes(!v.show_hitboxes)),
                    v.show_hitboxes,
                    cx,
                )
                .xsmall()
                .tooltip("Attack hitboxes while they are active, like DSAnimStudio"),
            )
            .child(
                self.chip(
                    "m3d-follow",
                    "Follow enemy",
                    InspectorAction::View3d(View3dAction::Follow(!v.follow)),
                    v.follow,
                    cx,
                )
                .xsmall()
                .tooltip("Keep the enemy in frame while its attacks move it"),
            )
            .child(
                self.chip(
                    "m3d-effects",
                    "Effects",
                    InspectorAction::View3d(View3dAction::Effects(!v.overlay.effects)),
                    v.overlay.effects,
                    cx,
                )
                .xsmall()
                .tooltip("Effect meshes such as weapon-art petals and glows"),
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
        for quality in TextureQuality::ALL {
            controls = controls.child(
                self.chip(
                    format!("m3d-quality-{quality:?}"),
                    quality.label(),
                    InspectorAction::View3d(View3dAction::Quality(quality)),
                    v.quality == quality,
                    cx,
                )
                .xsmall()
                .tooltip("Texture quality: Low 512 px, High 2048 px, Full original mips"),
            );
        }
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
