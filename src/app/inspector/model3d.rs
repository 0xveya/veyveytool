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
mod input;
mod loading;
mod navigation;
mod scene;
mod view;
use input::Drag;

use veyveytool_inspector::model::{
    self, Animation, Camera, Effects, Model, Overlay, TextureQuality, Vec3,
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
    rest_focus: HashMap<(Title, u32, u64), Vec3>,
    frames: Rc<frames::Pipeline>,
    presentation: Rc<RefCell<frames::Presentation>>,
    camera: Camera,
    view_of: Option<(Title, u32)>,
    /// Which of the enemies with that model it is.
    encounter: u32,
    pub(super) overlay: Overlay,
    /// What the overlay's hitboxes and effects were last computed from.
    active: Option<view::ActiveAt>,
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
            encounter: 0,
            overlay: Overlay {
                player: Some((3.0, 0.0)),
                distance_labels: true,
                angle_guides: true,
                ..Overlay::default()
            },
            active: None,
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

impl View3d {
    pub(super) fn cancel_drag(&mut self) {
        self.drag = None;
    }

    pub(super) fn invalidate(&self) {
        self.frames.close();
        self.cancel_export();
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
    /// The ground zones of an act (`act`, else the act whose attack
    /// `animation` is), for the 3D view and GIF export. Only from a fight
    /// tree that is already built (it is never built here); empty when "Act
    /// ranges" is off.
    pub(super) fn ground_zones(
        &self,
        title: Title,
        act: Option<u32>,
        animation: Option<u64>,
    ) -> Vec<veyveytool_inspector::model::GroundZone> {
        let Some((_, Some(tree))) = &self.inspector.encounters[title].tree.cache else {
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
}

fn hex3(c: u32) -> [u8; 3] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}
