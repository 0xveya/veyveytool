//! One frame of the viewport: what to draw, and presenting the pixels the
//! render worker finished.
use super::*;

const MAX_FRAME: [f32; 2] = [2560.0, 1600.0];

/// The clip that poses the model.
pub(super) struct Clip {
    pub selected: Option<u64>,
    /// The selected animation or the idle one, if the model has it.
    pub id: Option<u64>,
    pub animation: Option<Arc<Animation>>,
    pub time: f32,
}

/// Everything the worker needs for the frame being painted.
pub(super) struct Scene {
    pub generation: u64,
    pub model: Arc<Model>,
    pub animation: Option<Arc<Animation>>,
    pub time: f32,
    /// Where the chain's earlier attacks carried the model.
    pub root: model::Mat4,
    /// Where the model rests, so the camera follows only its movement.
    pub rest: Vec3,
    pub camera: Camera,
    pub overlay: Overlay,
    pub follow: bool,
    /// Playing or navigating: trade sharpness for speed.
    pub interactive: bool,
    /// The last input was a moment ago; keep frames coming.
    pub settling: bool,
    pub input: Option<std::time::Instant>,
}

/// How many seconds the playhead covers: the timeline's length, unless it is
/// too short to be real (Dark Souls II TAEs carry no event times), then the
/// clip's own.
pub(super) fn clip_length(timeline: Option<f32>, clip: f32) -> f32 {
    timeline
        .filter(|length| *length > 0.2)
        .unwrap_or(clip)
        .max(0.1)
}

/// The render size for a viewport of physical pixels, shrunk to the largest
/// frame in proportion; `None` when it is too small to show anything.
fn frame_size(width: f32, height: f32) -> Option<[usize; 2]> {
    let shrink = (MAX_FRAME[0] / width).min(MAX_FRAME[1] / height).min(1.0);
    let size = [(width * shrink) as usize, (height * shrink) as usize];
    (size[0] >= 16 && size[1] >= 16).then_some(size)
}

pub(super) fn timing_log() -> bool {
    std::env::var_os("VEYVEYTOOL_3D_TIMING").is_some()
}

impl Scene {
    fn key(&self, size: [usize; 2]) -> frames::Key {
        frames::Key {
            scene: self.generation,
            animation: self
                .animation
                .as_ref()
                .map_or(0, |a| Arc::as_ptr(a) as usize),
            time: self.time,
            root: self.root,
            rest: self.rest,
            camera: self.camera,
            overlay: self.overlay.clone(),
            follow: self.follow,
            size,
            interactive: self.interactive,
        }
    }

    pub(super) fn paint(
        &self,
        frames: &frames::Pipeline,
        shown: &mut frames::Presentation,
        bounds: Bounds<Pixels>,
        window: &mut Window,
    ) {
        let scale = window.scale_factor();
        let Some(size) = frame_size(
            f32::from(bounds.size.width) * scale,
            f32::from(bounds.size.height) * scale,
        ) else {
            return;
        };
        let key = self.key(size);
        if shown.scene != Some(key.scene) {
            if let Some(old) = shown.image.take() {
                let _ = window.drop_image(old);
            }
            shown.scene = Some(key.scene);
        }
        if shown.submitted.as_ref() != Some(&key) {
            let camera_moved = shown
                .submitted
                .as_ref()
                .is_none_or(|previous| previous.camera != key.camera);
            frames.submit(frames::Request {
                key: key.clone(),
                model: self.model.clone(),
                animation: self.animation.clone(),
                requested: std::time::Instant::now(),
                input: self.input.filter(|_| camera_moved),
            });
            shown.submitted = Some(key);
        }
        if let Some(frame) = frames
            .take()
            .filter(|frame| frame.key.scene == self.generation)
        {
            present(frame, shown, window);
        }
        if let Some(image) = &shown.image {
            let _ = window.paint_image(bounds, bounds, Corners::default(), image.clone(), 0, false);
        }
        if frames.busy() || self.settling || shown.fps() > 0.0 {
            window.request_animation_frame();
        }
    }
}

/// Swap the finished frame in for the one on screen.
fn present(frame: frames::Frame, shown: &mut frames::Presentation, window: &mut Window) {
    let [width, height] = frame.size;
    let Some(buffer) = image::RgbaImage::from_raw(width, height, frame.pixels) else {
        return;
    };
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
    if let Some(old) = shown.image.replace(image) {
        let _ = window.drop_image(old);
    }
    shown.presented();
    if timing_log() {
        eprintln!(
            "3d {}x{} queue {:.1} ms render {:.1} ms submit-age {:.1} ms input-submit {:?}",
            width,
            height,
            frame.queued.as_secs_f64() * 1000.0,
            frame.rendered.as_secs_f64() * 1000.0,
            frame.requested.elapsed().as_secs_f64() * 1000.0,
            frame.input.map(|at| at.elapsed()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{clip_length, frame_size};

    #[test]
    fn frames_keep_their_shape_and_skip_empty_viewports() {
        assert_eq!(frame_size(800., 600.), Some([800, 600]));
        assert_eq!(frame_size(5120., 1600.), Some([2560, 800]));
        assert_eq!(frame_size(1600., 3200.), Some([800, 1600]));
        assert_eq!(frame_size(0., 0.), None);
        assert_eq!(frame_size(900., 15.), None);
    }

    #[test]
    fn clips_give_the_length_when_the_timeline_has_none() {
        assert_eq!(clip_length(Some(2.5), 3.), 2.5);
        assert_eq!(clip_length(Some(0.1), 3.), 3.);
        assert_eq!(clip_length(None, 0.), 0.1);
    }
}
