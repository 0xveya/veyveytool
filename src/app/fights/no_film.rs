//! Without the 3D view, attacks are only shown in pictures.
use super::*;
use veyveytool_core::fights::attacks::{combos::Path, single::Single};

#[derive(Default)]
pub(in crate::app) struct Film;

impl Film {
    pub(super) fn hide(&mut self) {}

    pub(super) fn is_shown(&self) -> bool {
        false
    }

    pub(super) fn part_of_attack(&self) -> Option<f32> {
        None
    }

    pub(super) fn key(&mut self, _: &str, _: bool) -> bool {
        false
    }
}

impl FightsState {
    pub(super) fn replay_on(&mut self) {}

    pub(super) fn renew_replay(&mut self) {}
}

impl Desktop {
    pub(super) fn replayed(
        &self,
        _: impl Into<ElementId>,
        view: Div,
        _: super::replies::Tries,
        _: Option<Edit>,
        _: &Context<Self>,
    ) -> Div {
        view
    }

    pub(super) fn is_film_playing(&self) -> bool {
        false
    }

    pub(super) fn film_view(
        &mut self,
        _: (FeatureContext, u32),
        _: &Single,
        _: (f32, f32),
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<AnyElement> {
        None
    }

    pub(super) fn combos_film(
        &mut self,
        _: FeatureContext,
        _: &Attacks,
        _: &Path,
        _: (f32, f32),
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<AnyElement> {
        None
    }
}
