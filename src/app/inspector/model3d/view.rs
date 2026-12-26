//! The pane itself: gathers what is on screen this frame and lays the menus
//! and labels over it.
use super::scene::{Clip, Scene, clip_length, timing_log};
use super::*;
use std::sync::Weak;
use veyveytool_inspector::model::{Active, Mat4, SpriteTextures, root_motion};

/// Everything the hitboxes and effects on the overlay depend on. While nothing
/// of it changes (a paused clip under a turning camera) they stay as they are.
pub(super) struct ActiveAt {
    data: Weak<EnemyData>,
    model: Weak<Model>,
    animation: Option<Weak<Animation>>,
    effects: Option<Weak<Effects>>,
    clip: Option<u64>,
    time: f32,
    hitboxes: bool,
    label: Option<String>,
}

impl ActiveAt {
    fn is_same(&self, other: &Self) -> bool {
        fn same<T>(a: &Option<Weak<T>>, b: &Option<Weak<T>>) -> bool {
            match (a, b) {
                (Some(a), Some(b)) => a.ptr_eq(b),
                (None, None) => true,
                _ => false,
            }
        }
        self.data.ptr_eq(&other.data)
            && self.model.ptr_eq(&other.model)
            && same(&self.animation, &other.animation)
            && same(&self.effects, &other.effects)
            && self.clip == other.clip
            && self.time.to_bits() == other.time.to_bits()
            && self.hitboxes == other.hitboxes
    }
}

fn notice(text: String) -> AnyElement {
    column().p_4().child(muted(text)).into_any_element()
}

impl View3d {
    /// Frame a newly selected enemy with the parts it shows.
    fn show_enemy(&mut self, title: Title, data: &EnemyData, model: &Model) {
        let enemy = (title, data.enemy.chr);
        if self.view_of == Some(enemy) && self.encounter == data.enemy.id {
            return;
        }
        let masks = model.parts(data).to_vec();
        self.camera = Camera::fit(model.rig.bounds(&masks));
        self.overlay.masks = masks;
        self.view_of = Some(enemy);
        self.encounter = data.enemy.id;
    }

    /// Bumped whenever another model is drawn, so its old frames are dropped.
    fn generation_of(&mut self, model: &Arc<Model>) -> u64 {
        if !self
            .scene_model
            .upgrade()
            .is_some_and(|previous| Arc::ptr_eq(&previous, model))
        {
            self.scene_generation += 1;
            self.scene_model = Arc::downgrade(model);
        }
        self.scene_generation
    }

    /// Where the model rests; bind-pose focus is cheap (no posing), clips
    /// bring theirs from the loader.
    fn rest_of(&self, (title, chr): (Title, u32), model: &Model, clip: Option<u64>) -> Vec3 {
        clip.and_then(|id| self.rest_focus.get(&(title, chr, id)).copied())
            .unwrap_or_else(|| model.rig.rest_focus(None))
    }
}

impl Desktop {
    pub(in crate::app::inspector) fn model_view(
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
            Some(Load::Ready(model)) => model.clone(),
            Some(Load::Failed(error)) => return notice(format!("No 3D model: {error}")),
            _ => return notice(format!("Loading the c{chr:04} model…")),
        };
        self.inspector.view3d.show_enemy(title, &data, &model);
        let clip = self.shown_clip(title, &data, &model, window, cx);
        let hit_label = self.update_overlay(title, &data, &model, &clip, cx);
        let scene = self.scene((title, chr), &model, &clip, cx);
        let focus = self
            .inspector
            .view3d
            .focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        let animation_label = match clip.selected {
            Some(id) => format!("{} · a{id}", self.attack_label(title, &data, id)),
            None => "Idle".into(),
        };
        let surface = div()
            .id(SharedString::from(format!("model3d-{title:?}")))
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .cursor_grab()
            .child(self.viewport(scene))
            .children(self.fps_label())
            .children(
                self.inspector
                    .view3d
                    .frames
                    .error
                    .clone()
                    .map(|e| muted(e).absolute().bottom_2().left_2()),
            )
            .track_focus(&focus);
        let player = &self.inspector.encounters[title].player;
        Self::viewport_input(surface, cx)
            .child(self.viewer_toolbar(title, &model, player.distance, player.angle, cx))
            .child(self.navigation_gizmo(cx))
            .child(
                column()
                    .absolute()
                    .bottom_2()
                    .left_2()
                    .right(dp(100.))
                    .child(label(animation_label).text_size(dp(12.)))
                    .children(
                        self.clip_status((title, chr), &clip)
                            .map(|s| muted(s).text_size(dp(10.))),
                    )
                    .children(hit_label.map(|s| muted(s).text_size(dp(10.)).text_color(BAD.rgb()))),
            )
            .into_any_element()
    }

    /// The selected animation at the playhead, or the idle pose (animation 0)
    /// without one. Moves the playhead on while it plays.
    fn shown_clip(
        &mut self,
        title: Title,
        data: &EnemyData,
        model: &Arc<Model>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Clip {
        let selected = self.inspector.encounters[title].playback.animation;
        let id = Some(selected.unwrap_or(0)).filter(|id| model.has_animation(data.motion(*id)));
        let motion = id.map(|id| data.motion(id));
        let animation =
            motion.and_then(|id| self.animation_3d(title, data.enemy.chr, model, id, cx));
        let mut time = 0.0;
        if let (Some(selected), Some(animation)) = (selected, &animation) {
            let timeline = data.tae.as_ref().and_then(|tae| {
                let anim = tae.animations.iter().find(|a| a.id == selected)?;
                Some(anim.active_length(tae.flavor))
            });
            self.tick_playback(title, clip_length(timeline, animation.duration), window, cx);
            time = self.inspector.encounters[title]
                .playback
                .playhead
                .min(animation.duration);
        }
        Clip {
            selected,
            id,
            motion,
            animation,
            time,
        }
    }

    /// Put this frame's hitboxes, effects, act ranges and player on the
    /// overlay. Returns what the active hitboxes are, for the label.
    fn update_overlay(
        &mut self,
        title: Title,
        data: &Arc<EnemyData>,
        model: &Arc<Model>,
        clip: &Clip,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let effects = if self.inspector.view3d.show_particles {
            self.effects_3d(title, data, model, cx)
        } else {
            None
        };
        let show_hitboxes = self.inspector.view3d.show_hitboxes;
        let mut at = ActiveAt {
            data: Arc::downgrade(data),
            model: Arc::downgrade(model),
            animation: clip.animation.as_ref().map(Arc::downgrade),
            effects: effects.as_ref().map(Arc::downgrade),
            clip: clip.id,
            time: clip.time,
            hitboxes: show_hitboxes,
            label: None,
        };
        let shown = self.inspector.view3d.active.as_ref();
        if !shown.is_some_and(|shown| shown.is_same(&at)) {
            let mut active = if show_hitboxes || effects.is_some() {
                active_at(data, model, clip, effects.as_deref())
            } else {
                Active::default()
            };
            if !show_hitboxes {
                active = Active {
                    sprites: active.sprites,
                    ..Active::default()
                };
            }
            at.label = (!active.labels.is_empty()).then(|| active.labels.join(" · "));
            let view = &mut self.inspector.view3d;
            view.overlay.hitboxes = active.hitboxes;
            view.overlay.blasts = active.blasts;
            view.overlay.sprites = active.sprites;
            view.active = Some(at);
        }
        // Where the act on screen can be picked: the act chosen in the fight
        // tree, else the one whose attack is playing.
        let zones = self.ground_zones(title, self.inspector.encounters[title].tree.focus, clip.id);
        let player = &self.inspector.encounters[title].player;
        let overlay = &mut self.inspector.view3d.overlay;
        if let Some(effects) = &effects
            && !Arc::ptr_eq(&overlay.sprite_textures.0, &effects.textures)
        {
            overlay.sprite_textures = SpriteTextures(effects.textures.clone());
        }
        overlay.zones = zones;
        overlay.player = Some((player.distance, player.angle));
        overlay.background = hex3(SURFACE.get());
        overlay.line = hex3(BORDER_STRONG.get());
        overlay.accent = hex3(ACCENT.get());
        self.inspector.view3d.active.as_ref()?.label.clone()
    }

    fn scene(
        &mut self,
        enemy: (Title, u32),
        model: &Arc<Model>,
        clip: &Clip,
        cx: &mut Context<Self>,
    ) -> Scene {
        let (root, rest) = self.chain_start(enemy, model, clip, cx);
        let playing = self.inspector.encounters[enemy.0]
            .playback
            .playing
            .is_some();
        let v = &mut self.inspector.view3d;
        let settling = v
            .last_input
            .is_some_and(|at| at.elapsed().as_millis() < 150);
        Scene {
            generation: v.generation_of(model),
            model: model.clone(),
            animation: clip.animation.clone(),
            time: clip.time,
            root,
            rest,
            camera: v.camera,
            overlay: v.overlay.clone(),
            follow: v.follow,
            interactive: playing || v.drag.is_some() || settling,
            settling,
            input: v.last_input,
        }
    }

    /// Root motion of the chain's earlier attacks, so combos travel, and where
    /// the model rested before the first of them.
    fn chain_start(
        &mut self,
        enemy: (Title, u32),
        model: &Arc<Model>,
        clip: &Clip,
        cx: &mut Context<Self>,
    ) -> (Mat4, Vec3) {
        let mut root = Mat4::IDENTITY;
        let mut rest =
            self.inspector
                .view3d
                .rest_of(enemy, model, clip.animation.as_ref().and(clip.motion));
        for (i, id) in self.inspector.encounters[enemy.0]
            .playback
            .chain
            .clone()
            .into_iter()
            .enumerate()
        {
            let id = self.current(enemy.0).map_or(id, |data| data.motion(id));
            if let Some(animation) = self.animation_3d(enemy.0, enemy.1, model, id, cx) {
                if i == 0 {
                    rest = self.inspector.view3d.rest_of(enemy, model, Some(id));
                }
                root *= root_motion(Some(&animation), animation.duration);
            }
        }
        (root, rest)
    }

    fn viewport(&self, scene: Scene) -> impl IntoElement + use<> {
        let v = &self.inspector.view3d;
        let frames = v.frames.clone();
        let presentation = v.presentation.clone();
        let painted = v.bounds.clone();
        canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, window, _| {
                *painted.borrow_mut() = bounds;
                scene.paint(&frames, &mut presentation.borrow_mut(), bounds, window);
            },
        )
        .size_full()
    }

    /// Frame rate and renderer, where there is room for them.
    fn fps_label(&self) -> Option<Div> {
        let v = &self.inspector.view3d;
        let size = v.bounds.borrow().size;
        if size.width < dp(420.) || size.height < dp(300.) {
            return None;
        }
        let renderer = if frames::GPU_ACTIVE.load(std::sync::atomic::Ordering::Relaxed) {
            "GPU"
        } else {
            "CPU"
        };
        Some(
            muted(format!(
                "{:.0} FPS · {renderer}",
                v.presentation.borrow().fps()
            ))
            .text_size(dp(10.))
            .absolute()
            .top_2()
            .right(dp(110.)),
        )
    }

    /// Why the model isn't posed by the selected animation, if it isn't.
    fn clip_status(&self, (title, chr): (Title, u32), clip: &Clip) -> Option<String> {
        if clip.animation.is_some() {
            return None;
        }
        let Some(id) = clip.motion else {
            return clip.selected.map(|_| "No animation file".into());
        };
        Some(match self.inspector.view3d.anims.get(&(title, chr, id)) {
            Some(Load::Failed(e)) => format!("Animation a{id}: {e}"),
            Some(Load::Loading) => format!("Loading a{id}…"),
            _ => format!("No animation data for a{id}"),
        })
    }
}

/// Hitboxes active at the playhead: attacks, projectiles and common behaviors
/// (TAE events -> BehaviorParam -> AtkParam / BulletParam), and the effects
/// they show.
fn active_at(data: &EnemyData, model: &Model, clip: &Clip, effects: Option<&Effects>) -> Active {
    let events = data
        .tae
        .as_ref()
        .and_then(|tae| tae.animations.iter().find(|a| Some(a.id) == clip.id))
        .map_or(&[][..], |animation| &animation.events);
    let started = std::time::Instant::now();
    let active = model.active_at(
        events,
        clip.animation.as_deref(),
        clip.time,
        data.enemy.behavior_variation,
        effects,
    );
    if timing_log() {
        eprintln!(
            "active_at {:.1} ms, {} sprites",
            started.elapsed().as_secs_f64() * 1000.0,
            active.sprites.len()
        );
    }
    active
}
