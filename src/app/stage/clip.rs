//! The animation a model plays, and what it has out while it does.
use super::*;
use std::sync::Weak;
use veyveytool_inspector::model::{Active, Effects, SpriteTextures, Target};
use veyveytool_inspector::{EnemyData, Event};

/// The clip that poses the model.
#[derive(Clone)]
pub(in crate::app) struct Clip {
    /// The animation whose events happen, if the model has it.
    pub id: Option<u64>,
    /// The animation whose motion it plays.
    pub motion: Option<u64>,
    pub animation: Option<Arc<Animation>>,
    pub time: f32,
}

/// Which hitboxes and projectiles show.
#[derive(Clone, Copy)]
pub(in crate::app) enum Hits<'a> {
    Hidden,
    /// Those of all events of the clip.
    All,
    /// Those of these events, which are always the same ones for a clip.
    Of(&'a [Event]),
}

/// How many seconds the playhead covers: the timeline's length, unless it is
/// too short to be real (Dark Souls II TAEs carry no event times), then the
/// clip's own.
pub(in crate::app) fn clip_length(timeline: Option<f32>, clip: f32) -> f32 {
    timeline
        .filter(|length| *length > 0.2)
        .unwrap_or(clip)
        .max(0.1)
}

/// Everything the hitboxes and effects on the overlay depend on. While nothing
/// of it changes (a paused clip under a turning camera) they stay as they are.
pub(super) struct ActiveAt {
    data: Weak<EnemyData>,
    model: Weak<Model>,
    animation: Option<Weak<Animation>>,
    effects: Option<Weak<Effects>>,
    clip: Option<u64>,
    time: f32,
    target: Target,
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
            && self.target == other.target
            && self.hitboxes == other.hitboxes
    }
}

impl Stage {
    /// Takes what a clip has out off the overlay.
    pub fn hide_active(&mut self) {
        self.overlay.hitboxes.clear();
        self.overlay.blasts.clear();
        self.overlay.sprites.clear();
        self.active = None;
    }

    /// Puts what the clip has out on the overlay: hitboxes and projectiles, some of them shot
    /// at the `target`, and what `effects` there are of it. Returns what the hitboxes are.
    pub fn show_active(
        &mut self,
        data: &Arc<EnemyData>,
        model: &Arc<Model>,
        clip: &Clip,
        effects: Option<&Arc<Effects>>,
        hits: Hits,
        target: Target,
    ) -> Option<String> {
        if let Some(effects) = effects
            && !Arc::ptr_eq(&self.overlay.sprite_textures.0, &effects.textures)
        {
            self.overlay.sprite_textures = SpriteTextures(effects.textures.clone());
        }
        let mut at = ActiveAt {
            data: Arc::downgrade(data),
            model: Arc::downgrade(model),
            animation: clip.animation.as_ref().map(Arc::downgrade),
            effects: effects.map(Arc::downgrade),
            clip: clip.id,
            time: clip.time,
            target,
            hitboxes: !matches!(hits, Hits::Hidden),
            label: None,
        };
        let shown = self.active.as_ref();
        if !shown.is_some_and(|shown| shown.is_same(&at)) {
            let events = data.tae.iter().flat_map(|tae| &tae.animations);
            let events = events.filter(|animation| Some(animation.id) == clip.id);
            let events = events.map(|animation| &animation.events[..]).next();
            let events = events.unwrap_or_default();
            let variation = data.enemy.behavior_variation;
            let out = |events: &[Event], effects: Option<&Arc<Effects>>| {
                let effects = effects.map(Arc::as_ref);
                active_at(events, variation, model, clip, target, effects)
            };
            let active = match hits {
                Hits::All => out(events, effects),
                Hits::Of(hits) => Active {
                    sprites: effects.map_or(Vec::new(), |_| out(events, effects).sprites),
                    ..out(hits, None)
                },
                Hits::Hidden => Active {
                    sprites: effects.map_or(Vec::new(), |_| out(events, effects).sprites),
                    ..Active::default()
                },
            };
            at.label = (!active.labels.is_empty()).then(|| active.labels.join(" · "));
            self.overlay.hitboxes = active.hitboxes;
            self.overlay.blasts = active.blasts;
            self.overlay.sprites = active.sprites;
            self.active = Some(at);
        }
        self.active.as_ref()?.label.clone()
    }
}

/// Hitboxes active at the playhead: attacks, projectiles and common behaviors
/// (TAE events -> BehaviorParam -> AtkParam / BulletParam), and the effects
/// they show.
fn active_at(
    events: &[Event],
    variation: Option<i32>,
    model: &Model,
    clip: &Clip,
    target: Target,
    effects: Option<&Effects>,
) -> Active {
    let started = Instant::now();
    let active = model.active_at(
        events,
        clip.animation.as_deref(),
        clip.time,
        variation,
        target,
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

#[cfg(test)]
mod tests {
    use super::clip_length;

    #[test]
    fn clips_give_the_length_when_the_timeline_has_none() {
        assert_eq!(clip_length(Some(2.5), 3.), 2.5);
        assert_eq!(clip_length(Some(0.1), 3.), 3.);
        assert_eq!(clip_length(None, 0.), 0.1);
    }
}
