//! A model in a pane: posed by an animation, drawn on a thread of its own, and seen through
//! a camera that the pointer moves like in Blender.
use super::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;
use veyveytool_inspector::model::{Animation, Camera, Mat4, Model, Overlay, Vec3, View};

mod clip;
mod frames;
mod input;
mod scene;

pub(super) use clip::{Clip, Hits, clip_length};
pub(super) use input::Drag;
use scene::Scene;

/// Finds one of the stages that there are.
pub(super) type Of = fn(&mut Desktop) -> &mut Stage;

pub(super) struct Stage {
    frames: Rc<frames::Pipeline>,
    presentation: Rc<RefCell<frames::Presentation>>,
    /// The model that was drawn last, and how often it was another one.
    model: std::sync::Weak<Model>,
    generation: u64,
    pub camera: Camera,
    pub overlay: Overlay,
    /// Keeps the model in view while its animation moves it.
    pub follow: bool,
    pub corners: Corners<Pixels>,
    /// How many pixels are drawn for each one that shows, along each side. More than one
    /// smooths a small picture of a model with fine textures.
    pub samples: usize,
    /// What the hitboxes and effects on the overlay were last worked out from.
    active: Option<clip::ActiveAt>,
    pub drag: Option<(Point<Pixels>, Drag)>,
    pub last_input: Option<Instant>,
    focus: Option<FocusHandle>,
    /// Where it was last painted, in the window.
    bounds: Rc<RefCell<Bounds<Pixels>>>,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            frames: Rc::default(),
            presentation: Rc::default(),
            model: std::sync::Weak::new(),
            generation: 0,
            camera: Camera::fit((Vec3::ZERO, Vec3::ZERO)),
            overlay: Overlay::default(),
            follow: true,
            corners: Corners::default(),
            samples: 1,
            active: None,
            drag: None,
            last_input: None,
            focus: None,
            bounds: Rc::default(),
        }
    }
}

/// How the model stands.
pub(super) struct Pose {
    pub animation: Option<Arc<Animation>>,
    /// Seconds into it.
    pub time: f32,
    /// Where it began.
    pub root: Mat4,
    /// Where the model rests, so that the camera only follows its movement.
    pub rest: Vec3,
}

impl Stage {
    pub fn cancel_drag(&mut self) {
        self.drag = None;
    }

    /// Ends the thread that draws, for a stage that is about to be replaced.
    pub fn close(&self) {
        self.frames.close();
    }

    /// Why nothing can be drawn.
    pub fn error(&self) -> Option<&String> {
        self.frames.error.as_ref()
    }

    pub fn bounds(&self) -> Bounds<Pixels> {
        *self.bounds.borrow()
    }

    pub fn fps(&self) -> f32 {
        self.presentation.borrow().fps()
    }

    /// Puts all of the model in view, from where it is seen by default.
    pub fn frame(&mut self, model: &Model) {
        let fit = Camera::fit(model.rig.bounds(&self.overlay.masks));
        self.camera = Camera {
            ortho: self.camera.ortho,
            ..fit
        };
    }

    /// Takes the keyboard, and what the keys below it do.
    pub fn focus_handle(&mut self, cx: &mut App) -> FocusHandle {
        self.focus.get_or_insert_with(|| cx.focus_handle()).clone()
    }

    /// Changes whenever another model is drawn, so that old frames of the one before are
    /// dropped.
    fn generation_of(&mut self, model: &Arc<Model>) -> u64 {
        let previous = self.model.upgrade();
        if !previous.is_some_and(|previous| Arc::ptr_eq(&previous, model)) {
            self.generation += 1;
            self.model = Arc::downgrade(model);
        }
        self.generation
    }

    /// The model in this pose.
    pub fn picture(
        &mut self,
        model: &Arc<Model>,
        pose: Pose,
        is_playing: bool,
    ) -> impl IntoElement + use<> {
        const SETTLES: u128 = 150;
        let settling = self
            .last_input
            .is_some_and(|at| at.elapsed().as_millis() < SETTLES);
        let scene = Scene {
            generation: self.generation_of(model),
            model: model.clone(),
            pose,
            camera: self.camera,
            overlay: self.overlay.clone(),
            follow: self.follow,
            corners: self.corners,
            samples: self.samples,
            interactive: is_playing || self.drag.is_some() || settling,
            settling,
            input: self.last_input,
        };
        let frames = self.frames.clone();
        let presentation = self.presentation.clone();
        let painted = self.bounds.clone();
        canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, window, _| {
                *painted.borrow_mut() = bounds;
                scene.paint(&frames, &mut presentation.borrow_mut(), bounds, window);
            },
        )
        .size_full()
    }
}

/// Whether the last frame of any stage was drawn by the graphics card.
pub(super) fn is_on_gpu() -> bool {
    frames::GPU_ACTIVE.load(std::sync::atomic::Ordering::Relaxed)
}

fn timing_log() -> bool {
    std::env::var_os("VEYVEYTOOL_3D_TIMING").is_some()
}
