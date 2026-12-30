//! The pane itself: gathers what is on screen this frame and lays the menus
//! and labels over it.
use super::*;
use crate::app::stage::{Bones, Clip, Hits, Pose, clip_length, is_on_gpu};
use veyveytool_inspector::model::{Mat4, Target, player_position, root_motion};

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
        self.stage.camera = Camera::fit(model.rig.bounds(&masks));
        self.stage.overlay.masks = masks;
        self.view_of = Some(enemy);
        self.encounter = data.enemy.id;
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
        let pose = self.pose((title, chr), &model, &clip, cx);
        let playback = &self.inspector.encounters[title].playback;
        let (selected, is_playing) = (playback.animation, playback.playing.is_some());
        let stage = &mut self.inspector.view3d.stage;
        let picture = stage.picture(&model, pose, is_playing);
        let focus = stage.focus_handle(cx);
        let animation_label = match selected {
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
            .child(picture)
            .children(self.fps_label())
            .children(
                self.inspector
                    .view3d
                    .stage
                    .error()
                    .cloned()
                    .map(|e| muted(e).absolute().bottom_2().left_2()),
            )
            .track_focus(&focus);
        let player = &self.inspector.encounters[title].player;
        let surface = Self::stage_input(surface, |this| &mut this.inspector.view3d.stage, cx);
        Self::viewer_input(surface, cx)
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
                        self.clip_status((title, chr), selected, &clip)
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
        let player = &self.inspector.encounters[title].player;
        let player = player_position(player.distance, player.angle);
        let (root, _) = self.chain_start((title, data.enemy.chr), model, clip, cx);
        let target = Target::At(root.inverse().transform_point3(player));
        let view = &mut self.inspector.view3d;
        let hits = if view.show_hitboxes {
            Hits::All
        } else {
            Hits::Hidden
        };
        let effects = effects.as_ref();
        let label = (view.stage).show_active(data, model, clip, effects, hits, target);
        // Where the act on screen can be picked: the act chosen in the fight
        // tree, else the one whose attack is playing.
        let zones = self.ground_zones(title, self.inspector.encounters[title].tree.focus, clip.id);
        let player = &self.inspector.encounters[title].player;
        let overlay = &mut self.inspector.view3d.stage.overlay;
        overlay.zones = zones;
        overlay.player = Some((player.distance, player.angle));
        overlay.background = hex3(SURFACE.get());
        overlay.line = hex3(BORDER_STRONG.get());
        overlay.accent = hex3(ACCENT.get());
        label
    }

    fn pose(
        &mut self,
        enemy: (Title, u32),
        model: &Arc<Model>,
        clip: &Clip,
        cx: &mut Context<Self>,
    ) -> Pose {
        let (root, rest) = self.chain_start(enemy, model, clip, cx);
        Pose {
            bones: Bones::Played(clip.animation.clone(), clip.time),
            root,
            rest,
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

    /// Frame rate and renderer, where there is room for them.
    fn fps_label(&self) -> Option<Div> {
        let stage = &self.inspector.view3d.stage;
        let size = stage.bounds().size;
        if size.width < dp(420.) || size.height < dp(300.) {
            return None;
        }
        let renderer = if is_on_gpu() { "GPU" } else { "CPU" };
        Some(
            muted(format!("{:.0} FPS · {renderer}", stage.fps()))
                .text_size(dp(10.))
                .absolute()
                .top_2()
                .right(dp(110.)),
        )
    }

    /// Why the model isn't posed by the selected animation, if it isn't.
    fn clip_status(
        &self,
        (title, chr): (Title, u32),
        selected: Option<u64>,
        clip: &Clip,
    ) -> Option<String> {
        if clip.animation.is_some() {
            return None;
        }
        let Some(id) = clip.motion else {
            return selected.map(|_| "No animation file".into());
        };
        Some(match self.inspector.view3d.anims.get(&(title, chr, id)) {
            Some(Load::Failed(e)) => format!("Animation a{id}: {e}"),
            Some(Load::Loading) => format!("Loading a{id}…"),
            _ => format!("No animation data for a{id}"),
        })
    }
}
