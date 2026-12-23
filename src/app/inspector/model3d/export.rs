//! Capture an immutable export request and report background progress in the status line.
use super::*;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use veyveytool_thumbnails::export::{self, Artifact, Progress, Settings};

type SharedProgress = Arc<Mutex<Option<Progress>>>;

pub(super) struct Export {
    cancel: Arc<AtomicBool>,
    progress: SharedProgress,
}

impl Drop for Export {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl View3d {
    pub(in crate::app::inspector) fn clear_export(&mut self) {
        self.export = None;
    }

    pub(super) fn cancel_export(&self) {
        if let Some(export) = &self.export {
            export.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Desktop {
    pub(in crate::app::inspector) fn copy_gif_button(
        &self,
        id: impl Into<SharedString>,
        animations: Vec<u64>,
        cx: &Context<Self>,
    ) -> Button {
        self.button(
            id,
            "Copy GIF",
            Action::Inspector(InspectorAction::CopyGif(animations)),
            self.inspector.view3d.export.is_none(),
            cx,
        )
        .xsmall()
        .tooltip("Copy the resolved animation chain as an animated GIF and save it to Pictures")
    }

    /// The same export as `copy_gif_button`, as a compact icon for dense rows.
    pub(in crate::app::inspector) fn copy_gif_icon(
        &self,
        id: impl Into<SharedString>,
        animations: Vec<u64>,
        cx: &Context<Self>,
    ) -> Button {
        self.icon_button(
            id,
            "image",
            "Copy as GIF (also saved to Pictures)",
            Action::Inspector(InspectorAction::CopyGif(animations)),
            self.inspector.view3d.export.is_none(),
            cx,
        )
        .xsmall()
    }

    /// Export `animations` as one GIF, copy it and save it to Pictures.
    pub(in crate::app::inspector) fn copy_gif(
        &mut self,
        animations: Vec<u64>,
        cx: &mut Context<Self>,
    ) {
        let job = match self.gif_job(animations) {
            Ok(job) => job,
            Err(reason) => {
                self.feedback.status = reason.into();
                return;
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new(Some(Progress::Loading)));
        self.inspector.view3d.export = Some(Export {
            cancel: cancel.clone(),
            progress: progress.clone(),
        });
        self.feedback.status = progress_text(Progress::Loading);
        let generation = self.inspector.generation;
        let shared = progress.clone();
        cx.spawn(async move |this, cx| {
            let worker = shared.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    job.run(&cancel, |p| {
                        *worker.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.inspector.generation == generation && this.exporting(&shared) {
                    this.finish_gif(result, cx);
                }
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let keep = this.update(cx, |this, cx| this.show_gif_progress(&progress, cx));
                if !keep.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Everything the export needs, taken from the 3D view as it is now, or
    /// why it can't start.
    fn gif_job(&self, animations: Vec<u64>) -> Result<GifJob, &'static str> {
        let v = &self.inspector.view3d;
        if v.export.is_some() {
            return Err("A GIF is already exporting; cancel it in the 3D view first");
        }
        let Some(first) = animations.first().copied() else {
            return Err("This act has no playable animation");
        };
        let title = self
            .inspector_title(self.context())
            .ok_or("Select a supported game before exporting a GIF")?;
        let data = self
            .current(title)
            .ok_or("Select an enemy before exporting a GIF")?;
        let Some(Load::Ready(catalog)) = self.inspector.enemies.catalogs.get(&title) else {
            return Err("Wait for the game catalog to load before exporting a GIF");
        };
        let chr = data.enemy.chr;
        let mut overlay = v.overlay.clone();
        let player = &self.inspector.player;
        overlay.player = Some((player.distance, player.angle));
        overlay.background = hex3(SURFACE);
        overlay.accent = hex3(self.ui.appearance.accent());
        overlay.hitboxes.clear();
        overlay.blasts.clear();
        overlay.sprites.clear();
        // The exported act's own ranges, not whatever the 3D view shows.
        overlay.zones = self.ground_zones(None, Some(first));
        let effects = if v.show_particles && title == Title::EldenRing {
            match v.effects.get(&(title, chr, data.enemy.behavior_variation)) {
                Some(Load::Ready(effects)) => GifEffects::Loaded(effects.clone()),
                _ => GifEffects::Load,
            }
        } else {
            GifEffects::Off
        };
        let size = v.bounds.borrow().size;
        Ok(GifJob {
            catalog: catalog.clone(),
            model: match v.models.get(&(title, chr)) {
                Some(Load::Ready(model)) => Some(model.clone()),
                _ => None,
            },
            quality: v.quality,
            camera: (v.view_of == Some((title, chr))).then_some(v.camera),
            overlay,
            effects,
            follow: v.follow,
            show_hitboxes: v.show_hitboxes,
            height: gif_height(f32::from(size.width), f32::from(size.height)),
            data,
            animations,
        })
    }

    /// Whether the export reporting to `progress` is still the current one.
    fn exporting(&self, progress: &SharedProgress) -> bool {
        self.inspector
            .view3d
            .export
            .as_ref()
            .is_some_and(|export| Arc::ptr_eq(&export.progress, progress))
    }

    fn finish_gif(
        &mut self,
        result: anyhow::Result<(Artifact, Option<String>)>,
        cx: &mut Context<Self>,
    ) {
        self.inspector.view3d.export = None;
        self.feedback.status = match result {
            Ok((artifact, copy_error)) => {
                #[cfg(not(target_os = "linux"))]
                cx.write_to_clipboard(ClipboardItem {
                    entries: vec![
                        ClipboardEntry::ExternalPaths(ExternalPaths(
                            vec![artifact.path.clone()].into(),
                        )),
                        ClipboardEntry::Image(Image::from_bytes(
                            ImageFormat::Gif,
                            artifact.gif.clone(),
                        )),
                    ],
                });
                saved_text(&artifact, copy_error)
            }
            Err(error) => format!("{error:#}"),
        };
        cx.notify();
    }

    /// Put new progress in the status line; false once the export is over.
    fn show_gif_progress(&mut self, progress: &SharedProgress, cx: &mut Context<Self>) -> bool {
        if !self.exporting(progress) {
            return false;
        }
        let latest = progress.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(latest) = latest {
            self.feedback.status = progress_text(latest);
            cx.notify();
        }
        true
    }
}

/// The game's effects for an export.
enum GifEffects {
    Off,
    /// The ones the 3D view already has.
    Loaded(Arc<Effects>),
    /// Not loaded yet: read them along with the model.
    Load,
}

/// A snapshot of what to export, so later changes in the view don't affect it.
struct GifJob {
    catalog: Arc<Catalog>,
    data: Arc<EnemyData>,
    animations: Vec<u64>,
    /// The loaded model, else it is read at `quality`.
    model: Option<Arc<Model>>,
    quality: TextureQuality,
    /// The view's camera, when it shows this enemy.
    camera: Option<Camera>,
    overlay: Overlay,
    effects: GifEffects,
    follow: bool,
    show_hitboxes: bool,
    height: u32,
}

impl GifJob {
    /// Render, save and copy the GIF. A failed copy still counts as saved and
    /// comes back beside the artifact.
    fn run(
        self,
        cancel: &AtomicBool,
        report: impl Fn(Progress),
    ) -> anyhow::Result<(Artifact, Option<String>)> {
        let Self {
            catalog,
            data,
            animations,
            model,
            quality,
            camera,
            mut overlay,
            effects,
            follow,
            show_hitboxes,
            height,
        } = self;
        let chr = data.enemy.chr;
        let model = match model {
            Some(model) => model,
            None => Arc::new(catalog.model_with_quality(chr, quality)?),
        };
        if overlay.masks.is_empty() {
            overlay.masks = model.default_masks.clone();
        }
        let destination = export::destination(&data.enemy.label(), &animations)?;
        let effects = match effects {
            GifEffects::Off => None,
            GifEffects::Loaded(effects) => Some(effects),
            GifEffects::Load => {
                let events = data
                    .tae
                    .iter()
                    .flat_map(|t| t.animations.iter())
                    .flat_map(|a| a.events.iter());
                let ids = model.effect_ids(events, data.enemy.behavior_variation);
                catalog.effects(chr, &ids).ok().map(Arc::new)
            }
        };
        let settings = Settings {
            effects,
            animations,
            camera: camera.unwrap_or_else(|| Camera::fit(model.rig.bounds(&model.default_masks))),
            overlay,
            follow,
            show_hitboxes,
            height,
        };
        let artifact = export::render(&model, &data, &settings, &destination, cancel, &report)?;
        if cancel.load(Ordering::Relaxed) {
            anyhow::bail!("GIF export cancelled");
        }
        report(Progress::Copying);
        #[cfg(target_os = "linux")]
        let copy_error = export::copy(&artifact).err().map(|e| format!("{e:#}"));
        #[cfg(not(target_os = "linux"))]
        let copy_error: Option<String> = None;
        Ok((artifact, copy_error))
    }
}

/// The height of a 480-pixel-wide GIF shaped like the viewport.
fn gif_height(width: f32, height: f32) -> u32 {
    (480.0 * height / width.max(1.0))
        .round()
        .clamp(120.0, 960.0) as u32
}

fn progress_text(progress: Progress) -> String {
    match progress {
        Progress::Loading => "GIF · loading animations…".into(),
        Progress::Rendering { done, total } => format!(
            "GIF · {done}/{total} frames · {}%",
            done * 100 / total.max(1)
        ),
        Progress::Saving => "GIF · saving…".into(),
        Progress::Copying => "GIF · copying…".into(),
    }
}

fn saved_text(artifact: &Artifact, copy_error: Option<String>) -> String {
    let path = artifact.path.display();
    match copy_error {
        Some(error) => format!("Saved GIF to {path}; clipboard unavailable: {error}"),
        None => format!(
            "Copied GIF · {} frames · {:.1} s · {:.1} MB · {path}",
            artifact.frames,
            artifact.elapsed.as_secs_f32(),
            artifact.gif.len() as f32 / 1_000_000.0
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{Progress, gif_height, progress_text};

    #[test]
    fn gifs_take_the_viewport_shape_within_limits() {
        assert_eq!(gif_height(960., 540.), 270);
        assert_eq!(gif_height(1000., 10.), 120);
        assert_eq!(gif_height(100., 4000.), 960);
        // The 3D view was never painted.
        assert_eq!(gif_height(0., 0.), 120);
    }

    #[test]
    fn progress_survives_an_unknown_frame_count() {
        let text = |done, total| progress_text(Progress::Rendering { done, total });
        assert_eq!(text(0, 0), "GIF · 0/0 frames · 0%");
        assert_eq!(text(30, 120), "GIF · 30/120 frames · 25%");
    }
}
