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
mod export;
mod frames;
mod navigation;

const MAX_FRAME: [f32; 2] = [2560.0, 1600.0];

use veyveytool_inspector::model::{
    Animation, Camera, Effects, Model, Overlay, SpriteTextures, TextureQuality, root_motion,
};

pub(in crate::app) struct View3d {
    export: Option<export::Export>,
    quality: TextureQuality,
    settings_loaded: bool,
    settings_loading: bool,
    sources: HashMap<Title, Arc<Catalog>>,
    scene_model: std::sync::Weak<Model>,
    scene_generation: u64,
    models: HashMap<(Title, u32), Load<Arc<Model>>>,
    anims: HashMap<(Title, u32, u64), Load<Arc<Animation>>>,
    /// Where each loaded clip's model rests (its first frame), computed with the
    /// clip off the UI thread so posing never runs in paint.
    rest_focus: HashMap<(Title, u32, u64), veyveytool_inspector::model::Vec3>,
    frames: Rc<frames::Pipeline>,
    presentation: Rc<RefCell<frames::Presentation>>,
    camera: Camera,
    view_of: Option<(Title, u32)>,
    pub(super) overlay: Overlay,
    drag: Option<(Point<Pixels>, Drag)>,
    last_input: Option<std::time::Instant>,
    focus: Option<FocusHandle>,
    show_hitboxes: bool,
    /// The game's particle effects (Elden Ring), per model and behavior
    /// variation (which bullets it fires).
    show_particles: bool,
    effects: HashMap<(Title, u32, Option<i32>), Load<Arc<Effects>>>,
    /// Draw where the selected act can be picked (distance and angle) on
    /// the ground.
    show_zones: bool,
    /// Keep the enemy in frame while attacks move it.
    follow: bool,
    /// Where the viewport was last painted (window coordinates).
    bounds: Rc<RefCell<Bounds<Pixels>>>,
}

/// The viewer settings file: a write in progress and the value to write next.
#[derive(Default)]
pub(super) struct SettingsSave {
    saving: bool,
    pending: Option<TextureQuality>,
}

impl Default for View3d {
    fn default() -> Self {
        Self {
            export: None,
            quality: TextureQuality::default(),
            settings_loaded: false,
            settings_loading: false,
            sources: HashMap::new(),
            scene_model: std::sync::Weak::new(),
            scene_generation: 0,
            models: HashMap::new(),
            anims: HashMap::new(),
            rest_focus: HashMap::new(),
            frames: Rc::new(frames::Pipeline::default()),
            presentation: Rc::new(RefCell::new(frames::Presentation::default())),
            camera: Camera::fit((Default::default(), Default::default())),
            view_of: None,
            overlay: Overlay {
                player: Some((3.0, 0.0)),
                distance_labels: true,
                angle_guides: true,
                ..Overlay::default()
            },
            drag: None,
            last_input: None,
            focus: None,
            show_hitboxes: true,
            show_particles: true,
            effects: HashMap::new(),
            show_zones: true,
            follow: true,
            bounds: Rc::new(RefCell::new(Bounds::default())),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drag {
    Navigate,
    Pan,
    Zoom,
    Axis(usize, bool),
    Place,
}

impl View3d {
    pub(super) fn cancel_drag(&mut self) {
        self.drag = None;
    }

    pub(super) fn invalidate(&self) {
        self.frames.close();
        self.cancel_export();
    }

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
    Zones(bool),
    DistanceLabels(bool),
    AngleGuides(bool),
    Effects(bool),
    Particles(bool),
    Follow(bool),
    Rings(bool),
    Mask(u8, bool),
    ResetCamera,
    CancelGif,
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
                if this.inspector.generation != generation {
                    return;
                }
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
                    Err(e) => this.feedback.status = format!("Load viewer settings: {e:#}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn ensure_model(&mut self, title: Title, chr: u32, cx: &mut Context<Self>) {
        let Some(Load::Ready(catalog)) = self.inspector.enemies.catalogs.get(&title) else {
            return;
        };
        let v = &mut self.inspector.view3d;
        if !v
            .sources
            .get(&title)
            .is_some_and(|source| Arc::ptr_eq(source, catalog))
        {
            v.models.retain(|(t, _), _| *t != title);
            v.anims.retain(|(t, _, _), _| *t != title);
            v.effects.retain(|(t, _, _), _| *t != title);
            v.sources.insert(title, catalog.clone());
            if v.view_of.is_some_and(|(t, _)| t == title) {
                v.view_of = None;
            }
        }
        if v.models.contains_key(&(title, chr)) {
            return;
        }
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
                    || !matches!(this.inspector.enemies.catalogs.get(&title), Some(Load::Ready(current)) if Arc::ptr_eq(current, &source))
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

    /// The enemy's effects, loaded once in the background (Elden Ring only:
    /// other games give none).
    fn effects_3d(
        &mut self,
        title: Title,
        data: &Arc<veyveytool_inspector::EnemyData>,
        model: &Arc<Model>,
        cx: &mut Context<Self>,
    ) -> Option<Arc<Effects>> {
        if title != Title::EldenRing {
            return None;
        }
        let chr = data.enemy.chr;
        let variation = data.enemy.behavior_variation;
        let key = (title, chr, variation);
        if let Some(state) = self.inspector.view3d.effects.get(&key) {
            return match state {
                Load::Ready(effects) => Some(effects.clone()),
                _ => None,
            };
        }
        let catalog = self.inspector.view3d.sources.get(&title)?.clone();
        self.inspector.view3d.effects.insert(key, Load::Loading);
        let (data, model) = (data.clone(), model.clone());
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let events = data
                        .tae
                        .iter()
                        .flat_map(|t| t.animations.iter())
                        .flat_map(|a| a.events.iter());
                    let ids = model.effect_ids(events, variation);
                    catalog.effects(chr, &ids)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let state = match result {
                    Ok(effects) => Load::Ready(Arc::new(effects)),
                    Err(e) => Load::Failed(format!("{e:#}")),
                };
                this.inspector.view3d.effects.insert(key, state);
                cx.notify();
            });
        })
        .detach();
        None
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
                Load::Ready(animation) => Some(animation.clone()),
                _ => None,
            };
        }
        self.inspector.view3d.anims.insert(key, Load::Loading);
        let model = model.clone();
        let source = model.clone();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move {
                model.animation(id).map(|a| {
                    a.map(|a| {
                        let rest = model.rig.rest_focus(Some(&a));
                        (Arc::new(a), rest)
                    })
                })
            }).await;
            let _ = this.update(cx, |this, cx| {
                if !matches!(this.inspector.view3d.models.get(&(title, chr)), Some(Load::Ready(current)) if Arc::ptr_eq(current, &source)) {
                    return;
                }
                if this.inspector.playback.animation == Some(id) && this.inspector.playback.playing.is_some() {
                    this.inspector.playback.playing = Some((std::time::Instant::now(), this.inspector.playback.playhead));
                }
                this.inspector.view3d.anims.insert(key, match result {
                    Ok(Some((a, rest))) => {
                        this.inspector.view3d.rest_focus.insert(key, rest);
                        Load::Ready(a)
                    }
                    Ok(None) => Load::Failed(format!("No playable clip for a{id}")),
                    Err(e) => Load::Failed(format!("{e:#}")),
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
        let stand = self.inspector.player.distance;
        let angle = self.inspector.player.angle;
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
        v.last_input = Some(std::time::Instant::now());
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
            self.inspector.player.distance = (d * 10.0).round() / 10.0;
            self.inspector.player.angle = a.round();
        }
    }

    fn save_viewer_settings(&mut self, cx: &mut Context<Self>) {
        if self.inspector.viewer_settings.saving {
            return;
        }
        let Some(quality) = self.inspector.viewer_settings.pending.take() else {
            return;
        };
        self.inspector.viewer_settings.saving = true;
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
            let _ = this.update(cx, |this, cx| {
                this.inspector.viewer_settings.saving = false;
                if let Err(error) = result {
                    this.set_status(format!("Save viewer settings: {error:#}"), true);
                }
                this.save_viewer_settings(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The ground zones of an act (`act`, else the act whose attack
    /// `animation` is), for the 3D view and GIF export. Only from a fight
    /// tree that is already built (it is never built here); empty when "Act
    /// ranges" is off.
    pub(super) fn ground_zones(
        &self,
        act: Option<u32>,
        animation: Option<u64>,
    ) -> Vec<veyveytool_inspector::model::GroundZone> {
        let Some((_, Some(tree))) = &self.inspector.tree.cache else {
            return Vec::new();
        };
        if !self.inspector.view3d.show_zones {
            return Vec::new();
        }
        let Some(act) = act.or_else(|| {
            animation
                .and_then(|id| u32::try_from(id % 1_000_000).ok())
                .and_then(|anim| tree.act_for_animation(anim))
        }) else {
            return Vec::new();
        };
        let reach = self
            .inspector
            .view3d
            .overlay
            .rings
            .last()
            .copied()
            .unwrap_or(8.0);
        let mut zones: Vec<_> = tree
            .zones(act)
            .into_iter()
            .map(|z| veyveytool_inspector::model::GroundZone {
                from: z.from,
                to: z.to.unwrap_or_else(|| reach.max(z.from + 4.0)),
                start: z.start,
                end: z.end,
                strength: z.chance as f32,
            })
            .collect();
        // Likelier zones are drawn last, on top.
        zones.sort_by(|a, b| a.strength.total_cmp(&b.strength));
        zones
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
                self.inspector.viewer_settings.pending = Some(quality);
                self.save_viewer_settings(cx);
            }
            View3dAction::Hitboxes(on) => v.show_hitboxes = on,
            View3dAction::Zones(on) => v.show_zones = on,
            View3dAction::DistanceLabels(on) => v.overlay.distance_labels = on,
            View3dAction::AngleGuides(on) => v.overlay.angle_guides = on,
            View3dAction::Effects(on) => v.overlay.effects = on,
            View3dAction::Particles(on) => v.show_particles = on,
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
            View3dAction::ResetCamera => {
                v.view_of = None;
                v.last_input = Some(std::time::Instant::now());
            }
            View3dAction::CancelGif => v.cancel_export(),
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
        let selected = self.inspector.playback.animation;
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
        if selected.is_some() && anim.is_some() {
            self.tick_playback(length, window);
        }
        let time = match &anim {
            Some(a) if selected.is_some() => self.inspector.playback.playhead.min(a.duration),
            _ => 0.0,
        };
        // Hitboxes active at the playhead: attacks, projectiles and common
        // behaviors (TAE events -> BehaviorParam -> AtkParam / BulletParam).
        let mut hitboxes = Vec::new();
        let mut blasts = Vec::new();
        let mut sprites = Vec::new();
        let mut hit_label = None;
        let effects = if self.inspector.view3d.show_particles {
            self.effects_3d(title, &data, &model, cx)
        } else {
            None
        };
        if self.inspector.view3d.show_hitboxes || effects.is_some() {
            let events = data
                .tae
                .as_ref()
                .and_then(|t| anim_id.and_then(|id| t.animations.iter().find(|a| a.id == id)))
                .map(|a| a.events.clone())
                .unwrap_or_default();
            let started = std::time::Instant::now();
            let active = model.active_at(
                &events,
                anim.as_deref(),
                time,
                data.enemy.behavior_variation,
                effects.as_deref(),
            );
            if std::env::var_os("VEYVEYTOOL_3D_TIMING").is_some() {
                eprintln!(
                    "active_at {:.1} ms, {} sprites",
                    started.elapsed().as_secs_f64() * 1000.0,
                    active.sprites.len()
                );
            }
            sprites = active.sprites;
            if self.inspector.view3d.show_hitboxes {
                hitboxes = active.hitboxes;
                blasts = active.blasts;
                if !active.labels.is_empty() {
                    hit_label = Some(active.labels.join(" · "));
                }
            }
        }
        // Where the act on screen can be picked: the act chosen in the fight
        // tree, else the one whose attack is playing.
        let zones = self.ground_zones(self.inspector.tree.focus, anim_id);
        let stand = self.inspector.player.distance;
        let angle = self.inspector.player.angle;
        let v = &mut self.inspector.view3d;
        if !v
            .scene_model
            .upgrade()
            .is_some_and(|previous| Arc::ptr_eq(&previous, &model))
        {
            v.scene_generation += 1;
            v.scene_model = Arc::downgrade(&model);
        }
        let scene = v.scene_generation;
        v.overlay.hitboxes = hitboxes;
        v.overlay.blasts = blasts;
        v.overlay.sprites = sprites;
        if let Some(effects) = &effects
            && !Arc::ptr_eq(&v.overlay.sprite_textures.0, &effects.textures)
        {
            v.overlay.sprite_textures = SpriteTextures(effects.textures.clone());
        }
        v.overlay.zones = zones;
        v.overlay.player = Some((stand, angle));
        v.overlay.background = hex3(SURFACE);
        v.overlay.line = hex3(0x3a3f4a);
        v.overlay.accent = hex3(self.ui.appearance.accent());
        let frames = v.frames.clone();
        let presentation = v.presentation.clone();
        let painted = v.bounds.clone();
        let camera = v.camera;
        let follow = v.follow;
        let overlay = v.overlay.clone();
        // Root motion of the chain's earlier attacks, so combos travel.
        let chain = self.inspector.playback.chain.clone();
        let mut chain_root = veyveytool_inspector::model::Mat4::IDENTITY;
        // Bind-pose focus is cheap (no posing); clips bring theirs from the loader.
        let rest_of = |this: &Self, id: Option<u64>| {
            id.and_then(|id| {
                this.inspector
                    .view3d
                    .rest_focus
                    .get(&(title, chr, id))
                    .copied()
            })
            .unwrap_or_else(|| model.rig.rest_focus(None))
        };
        let mut rest = rest_of(self, anim.as_ref().and(anim_id));
        for (i, id) in chain.into_iter().enumerate() {
            if let Some(a) = self.animation_3d(title, chr, &model, id, cx) {
                if i == 0 {
                    rest = rest_of(self, Some(id));
                }
                chain_root *= root_motion(Some(&a), a.duration);
            }
        }
        let settling = self
            .inspector
            .view3d
            .last_input
            .is_some_and(|at| at.elapsed().as_millis() < 150);
        let interactive = self.inspector.playback.playing.is_some()
            || self.inspector.view3d.drag.is_some()
            || settling;
        let input = self.inspector.view3d.last_input;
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
                    scene,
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
                        input: input.filter(|_| shown.submitted.as_ref().is_none_or(|previous| previous.camera != key.camera)),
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
                            "3d {}x{} queue {:.1} ms render {:.1} ms submit-age {:.1} ms input-submit {:?}",
                            frame.size[0],
                            frame.size[1],
                            frame.queued.as_secs_f64() * 1000.0,
                            frame.rendered.as_secs_f64() * 1000.0,
                            frame.requested.elapsed().as_secs_f64() * 1000.0,
                            frame.input.map(|at| at.elapsed()),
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
                if frames.busy() || settling || shown.fps() > 0.0 {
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
            .overflow_hidden()
            .cursor_grab()
            .child(viewport)
            .when(
                {
                    let bounds = self.inspector.view3d.bounds.borrow();
                    f32::from(bounds.size.width) >= 420. && f32::from(bounds.size.height) >= 300.
                },
                |surface| {
                    surface.child(
                        muted(format!(
                            "{:.0} FPS · {}",
                            self.inspector.view3d.presentation.borrow().fps(),
                            if frames::GPU_ACTIVE.load(std::sync::atomic::Ordering::Relaxed) {
                                "GPU"
                            } else {
                                "CPU"
                            }
                        ))
                        .text_size(px(10.))
                        .absolute()
                        .top_2()
                        .right(px(110.)),
                    )
                },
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
                    // Orbiting here must not also pan a canvas workspace.
                    cx.stop_propagation();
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
                    if let Some((_, Drag::Axis(axis, false))) = this.inspector.view3d.drag {
                        this.inspector.view3d.snap_axis(axis);
                    }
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
                if this.workspaces.pan.is_some() || this.workspaces.drag.is_some() {
                    this.inspector.view3d.drag = None;
                    return;
                }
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
                v.last_input = Some(std::time::Instant::now());
                match kind {
                    Drag::Place => {
                        this.place_player(e.position);
                    }
                    Drag::Pan => v
                        .camera
                        .pan(dx, dy, f32::from(v.bounds.borrow().size.height)),
                    Drag::Zoom => v.zoom_at(-dy / 20., from),
                    Drag::Axis(axis, moved) => {
                        let moved = moved || dx.abs() + dy.abs() > 0.5;
                        v.drag = Some((e.position, Drag::Axis(axis, moved)));
                        if moved {
                            v.camera.orbit(dx, dy);
                        }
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
                v.last_input = Some(std::time::Instant::now());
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
                this.inspector.view3d.last_input = Some(std::time::Instant::now());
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
        let animation_label = match selected {
            Some(id) => format!(
                "{} · a{id}",
                self.attack_label(self.context().game, &data, id)
            ),
            None => "Idle".into(),
        };
        let animation_state = match (anim_id, &anim) {
            (Some(id), None) => match self.inspector.view3d.anims.get(&(title, chr, id)) {
                Some(Load::Failed(e)) => Some(format!("Animation a{id}: {e}")),
                Some(Load::Loading) => Some(format!("Loading a{id}…")),
                _ => Some(format!("No animation data for a{id}")),
            },
            (None, _) if selected.is_some() => Some("No animation file".into()),
            _ => None,
        };
        surface
            .child(self.viewer_toolbar(&model, stand, angle, cx))
            .child(self.navigation_gizmo(cx))
            .child(
                column()
                    .absolute()
                    .bottom_2()
                    .left_2()
                    .right(px(100.))
                    .child(label(animation_label).text_size(px(12.)))
                    .children(animation_state.map(|s| muted(s).text_size(px(10.))))
                    .children(hit_label.map(|s| muted(s).text_size(px(10.)).text_color(rgb(NO)))),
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
