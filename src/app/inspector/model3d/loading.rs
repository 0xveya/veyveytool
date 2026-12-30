//! Background loads for the viewer: its settings, models, effects and clips.
use super::*;
use crate::settings::VIEWER;
use veyveytool_inspector::model::ViewerSettings;

impl View3d {
    pub(in crate::app::inspector) fn has_settings(&self) -> bool {
        self.settings_loaded
    }

    pub(in crate::app::inspector) fn model(
        &self,
        title: Title,
        chr: u32,
    ) -> Option<&Load<Arc<Model>>> {
        self.models.get(&(title, chr))
    }

    /// An animation, and where the body is when it begins.
    pub(in crate::app::inspector) fn animation(
        &self,
        title: Title,
        chr: u32,
        id: u64,
    ) -> Option<Load<(Arc<Animation>, Vec3)>> {
        let key = (title, chr, id);
        Some(match self.anims.get(&key)? {
            Load::Ready(animation) => Load::Ready((animation.clone(), *self.rest_focus.get(&key)?)),
            Load::Loading => Load::Loading,
            Load::Failed(error) => Load::Failed(error.clone()),
        })
    }
}

impl Desktop {
    pub(in crate::app::inspector) fn ensure_viewer_settings(&mut self, cx: &mut Context<Self>) {
        let v = &mut self.inspector.view3d;
        if v.settings_loaded || v.settings_loading {
            return;
        }
        v.settings_loading = true;
        let generation = self.inspector.generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async { config::load::<ViewerSettings>(VIEWER.file) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.inspector.generation != generation {
                    return;
                }
                let v = &mut this.inspector.view3d;
                v.settings_loaded = true;
                v.settings_loading = false;
                match result {
                    Ok(settings) => v.quality = settings.texture_quality,
                    Err(e) => this.feedback.status = format!("Load viewer settings: {e:#}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Takes over what's in another layer than `before`.
    #[cfg(feature = "lua")]
    pub(in crate::app) fn read_viewer_settings_again(
        &mut self,
        before: &config::Layer,
    ) -> anyhow::Result<()> {
        let v = &mut self.inspector.view3d;
        if v.settings_loaded {
            let now = ViewerSettings {
                texture_quality: v.quality,
            };
            let settings: ViewerSettings = config::load_again(VIEWER.file, &now, before)?;
            if v.quality != settings.texture_quality {
                v.quality = settings.texture_quality;
                v.models.clear();
                v.anims.clear();
            }
        }
        Ok(())
    }

    pub(in crate::app::inspector) fn ensure_model(
        &mut self,
        title: Title,
        chr: u32,
        cx: &mut Context<Self>,
    ) {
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
        self.forget_models((title, chr), cx);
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

    /// Forgets the models of enemies that aren't kept anymore, but for `shown`.
    fn forget_models(&mut self, shown: (Title, u32), cx: &mut Context<Self>) {
        let kept: Vec<_> = (self.inspector.enemies.data.iter())
            .filter_map(|((title, _), data)| match data {
                Load::Ready(data) => Some((*title, data.enemy.chr)),
                _ => None,
            })
            .chain([shown])
            .collect();
        let v = &mut self.inspector.view3d;
        v.anims.retain(|(t, chr, _), _| kept.contains(&(*t, *chr)));
        v.rest_focus
            .retain(|(t, chr, _), _| kept.contains(&(*t, *chr)));
        v.effects
            .retain(|(t, chr, _), _| kept.contains(&(*t, *chr)));
        let old: Vec<_> = (v.models)
            .extract_if(|model, _| !kept.contains(model))
            .collect();
        // It takes a moment to free their textures.
        cx.background_executor()
            .spawn(async move { drop(old) })
            .detach();
    }

    /// The enemy's effects, loaded once in the background (Elden Ring only:
    /// other games give none).
    pub(super) fn effects_3d(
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
        let source = catalog.clone();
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
                let current = this.inspector.view3d.sources.get(&title);
                if !current.is_some_and(|current| Arc::ptr_eq(current, &source)) {
                    return;
                }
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

    pub(in crate::app::inspector) fn animation_3d(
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
                if this.inspector.encounters[title].playback.animation.is_some() && this.inspector.encounters[title].playback.playing.is_some() {
                    this.inspector.encounters[title].playback.playing = Some((std::time::Instant::now(), this.inspector.encounters[title].playback.playhead));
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

    pub(super) fn save_viewer_settings(&mut self, cx: &mut Context<Self>) {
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
                        VIEWER.file,
                        &ViewerSettings {
                            texture_quality: quality,
                        },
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
}
