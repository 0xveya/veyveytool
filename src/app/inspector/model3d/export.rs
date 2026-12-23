//! Capture an immutable export request and report background progress in the status line.
use super::*;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use veyveytool_thumbnails::export::{self, Progress, Settings};

pub(super) struct Export {
    cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<Option<Progress>>>,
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

    pub(in crate::app::inspector) fn copy_gif(
        &mut self,
        animations: Vec<u64>,
        cx: &mut Context<Self>,
    ) {
        if self.inspector.view3d.export.is_some() {
            self.feedback.status =
                "A GIF is already exporting; cancel it in the 3D view first".into();
            return;
        }
        if animations.is_empty() {
            self.feedback.status = "This act has no playable animation".into();
            return;
        }
        let Some(title) = self.inspector_title(self.context()) else {
            self.feedback.status = "Select a supported game before exporting a GIF".into();
            return;
        };
        let Some(data) = self.current(title) else {
            self.feedback.status = "Select an enemy before exporting a GIF".into();
            return;
        };
        let Some(Load::Ready(catalog)) = self.inspector.enemies.catalogs.get(&title) else {
            self.feedback.status =
                "Wait for the game catalog to load before exporting a GIF".into();
            return;
        };
        let catalog = catalog.clone();
        let chr = data.enemy.chr;
        let boss = data.enemy.label();
        // The exported act's own ranges, not whatever the 3D view shows.
        let zones = self.ground_zones(None, animations.first().copied());
        let v = &mut self.inspector.view3d;
        let quality = v.quality;
        let model = match v.models.get(&(title, chr)) {
            Some(Load::Ready(model)) => Some(model.clone()),
            _ => None,
        };
        let camera = (v.view_of == Some((title, chr))).then_some(v.camera);
        let mut overlay = v.overlay.clone();
        overlay.player = Some((self.inspector.player.distance, self.inspector.player.angle));
        overlay.background = hex3(SURFACE);
        overlay.accent = hex3(self.ui.appearance.accent());
        overlay.hitboxes.clear();
        overlay.blasts.clear();
        overlay.zones = zones;
        let bounds = v.bounds.borrow();
        let height = (480.0 * f32::from(bounds.size.height) / f32::from(bounds.size.width).max(1.0))
            .round()
            .clamp(120.0, 960.0) as u32;
        let follow = v.follow;
        let show_hitboxes = v.show_hitboxes;
        overlay.sprites.clear();
        // The game's effects: the 3D view's, else loaded with the model.
        let variation = data.enemy.behavior_variation;
        let want_effects = v.show_particles && title == Title::EldenRing;
        let effects = match v.effects.get(&(title, chr, variation)) {
            Some(Load::Ready(effects)) if want_effects => Some(effects.clone()),
            _ => None,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new(Some(Progress::Loading)));
        v.export = Some(Export {
            cancel: cancel.clone(),
            progress: progress.clone(),
        });
        self.feedback.status = "GIF · loading animations…".into();
        let worker_progress = progress.clone();
        let completion_progress = progress.clone();
        let generation = self.inspector.generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let model = match model {
                        Some(model) => model,
                        None => Arc::new(catalog.model_with_quality(chr, quality)?),
                    };
                    let camera = camera
                        .unwrap_or_else(|| Camera::fit(model.rig.bounds(&model.default_masks)));
                    if overlay.masks.is_empty() {
                        overlay.masks = model.default_masks.clone();
                    }
                    let destination = export::destination(&boss, &animations)?;
                    let effects = effects.or_else(|| {
                        want_effects.then(|| {
                            let events = data
                                .tae
                                .iter()
                                .flat_map(|t| t.animations.iter())
                                .flat_map(|a| a.events.iter());
                            let ids = model.effect_ids(events, variation);
                            catalog.effects(chr, &ids).ok().map(Arc::new)
                        })?
                    });
                    let settings = Settings {
                        effects,
                        animations,
                        camera,
                        overlay,
                        follow,
                        show_hitboxes,
                        height,
                    };
                    let artifact =
                        export::render(&model, &data, &settings, &destination, &cancel, |p| {
                            *worker_progress.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
                        })?;
                    if cancel.load(Ordering::Relaxed) {
                        anyhow::bail!("GIF export cancelled");
                    }
                    *worker_progress.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(Progress::Copying);
                    #[cfg(target_os = "linux")]
                    let copy_error = export::copy(&artifact).err().map(|e| format!("{e:#}"));
                    #[cfg(not(target_os = "linux"))]
                    let copy_error: Option<String> = None;
                    Ok::<_, anyhow::Error>((artifact, copy_error))
                })
                .await;
            let _ =
                this.update(cx, |this, cx| {
                    if this.inspector.generation != generation
                        || !this.inspector.view3d.export.as_ref().is_some_and(|export| {
                            Arc::ptr_eq(&export.progress, &completion_progress)
                        })
                    {
                        return;
                    }
                    this.inspector.view3d.export = None;
                    match result {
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
                            let path = artifact.path.display();
                            this.feedback.status = match copy_error {
                                Some(error) => {
                                    format!("Saved GIF to {path}; clipboard unavailable: {error}")
                                }
                                None => format!(
                                    "Copied GIF · {} frames · {:.1} s · {:.1} MB · {path}",
                                    artifact.frames,
                                    artifact.elapsed.as_secs_f32(),
                                    artifact.gif.len() as f32 / 1_000_000.0
                                ),
                            };
                        }
                        Err(error) => this.feedback.status = format!("{error:#}"),
                    }
                    cx.notify();
                });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let keep = this
                    .update(cx, |this, cx| {
                        let Some(export) = &this.inspector.view3d.export else {
                            return false;
                        };
                        if !Arc::ptr_eq(&export.progress, &progress) {
                            return false;
                        }
                        let progress = export
                            .progress
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .take();
                        if let Some(progress) = progress {
                            this.feedback.status = match progress {
                                Progress::Loading => "GIF · loading animations…".into(),
                                Progress::Rendering { done, total } => format!(
                                    "GIF · {done}/{total} frames · {}%",
                                    done * 100 / total.max(1)
                                ),
                                Progress::Saving => "GIF · saving…".into(),
                                Progress::Copying => "GIF · copying…".into(),
                            };
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }
}
