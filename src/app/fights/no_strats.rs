//! Strats are notes, which are only there with the inspector.
use super::*;
pub(super) use veyveytool_core::fights::strats::Moment;

#[derive(Default)]
pub(in crate::app) struct State;

pub(super) struct Saved;

impl Saved {
    pub(super) fn has(&self, _: Moment) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::app) enum Spot {
    Try,
    Punish,
    Fight,
}

impl State {
    pub(super) fn is_shown(&self) -> bool {
        false
    }

    pub(super) fn go_back(&mut self) -> bool {
        false
    }

    pub(super) fn close(&mut self) {}

    pub(in crate::app) fn cancel(&mut self) -> bool {
        false
    }
}

impl Desktop {
    pub(super) fn load_strats(&mut self, _: &mut Context<Self>) {}

    pub(super) fn shows_strats(&self) -> bool {
        false
    }

    pub(super) fn star(
        &self,
        _: &Saved,
        _: (Spot, Moment),
        _: String,
        _: &Context<Self>,
    ) -> Option<AnyElement> {
        None
    }

    pub(super) fn saved(&self) -> Saved {
        Saved
    }

    pub(super) fn is_saving(&self, _: Spot, _: Moment) -> bool {
        false
    }

    pub(super) fn strats_button(&self, _: &Context<Self>) -> Option<AnyElement> {
        None
    }

    pub(super) fn strats_view(
        &mut self,
        _: FeatureContext,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<AnyElement> {
        None
    }
}
