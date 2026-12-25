//! What the panel over the game shows, and what happens when something on it
//! is chosen. Builds that can't draw in games only say so.
use super::*;

#[cfg(not(feature = "overlay"))]
impl Desktop {
    pub(super) fn fill_panel(&mut self, _: &mut Context<Self>) {}

    pub(super) fn switch_panel(
        &mut self,
        _: Option<&str>,
        _: &mut Context<Self>,
    ) -> Result<String, String> {
        Err("This build can't draw in games".into())
    }
}

#[cfg(feature = "overlay")]
pub(super) use shown::PanelState;

#[cfg(feature = "overlay")]
mod shown;
