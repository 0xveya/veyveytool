//! Without the 3D view, attacks are only shown in pictures.
use super::*;
use veyveytool_core::fights::attacks::single::Single;

#[derive(Default)]
pub(in crate::app) struct Film;

impl Film {
    pub(super) fn hide(&mut self) {}

    pub(super) fn part(&self) -> Option<f32> {
        None
    }

    pub(super) fn key(&mut self, _: &str, _: bool) -> bool {
        false
    }
}

impl Desktop {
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
}
