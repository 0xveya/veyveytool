//! What the panel over the game shows, and what happens when something on it
//! is chosen. Builds that can't draw in games only say so.
use super::*;

type Opening = tokio::sync::oneshot::Receiver<Result<(), String>>;

impl Desktop {
    pub(super) fn panel_hotkey(
        &mut self,
        value: Option<&str>,
        reply: Option<std::sync::mpsc::SyncSender<veyveytool_saves::Answer>>,
        cx: &mut Context<Self>,
    ) {
        let is_toggle = value.is_none_or(|value| matches!(value.trim(), "" | "toggle"));
        if is_toggle && self.is_same_press(false) {
            if let Some(reply) = reply {
                let _ = reply.try_send(Ok("The game heard it already".into()));
            }
            return;
        }
        let result = self.switch_panel(value, cx);
        cx.spawn(async move |this, cx| {
            let answer = match result {
                Ok(Some(opening)) => opening
                    .await
                    .unwrap_or_else(|_| Err("Panel opening cancelled".into()))
                    .map(|()| "Opened the panel".to_owned()),
                Ok(None) => Ok("Closed the panel".into()),
                Err(problem) => Err(problem),
            };
            if let Err(problem) = &answer {
                eprintln!("Game panel: {problem}");
                let _ = this.update(cx, |this, cx| {
                    this.set_status(format!("Game panel: {problem}"), true);
                    cx.notify();
                });
            }
            if let Some(reply) = reply {
                let _ = reply.try_send(answer);
            }
        })
        .detach();
    }
}

#[cfg(not(feature = "overlay"))]
impl Desktop {
    pub(super) fn fill_panel(&mut self, _: &mut Context<Self>) {}

    fn is_same_press(&mut self, _: bool) -> bool {
        false
    }

    pub(super) fn is_typed_in_game(&self, _: &str) -> bool {
        false
    }

    fn switch_panel(
        &mut self,
        _: Option<&str>,
        _: &mut Context<Self>,
    ) -> Result<Option<Opening>, String> {
        Err("This build can't draw in games".into())
    }
}

#[cfg(feature = "overlay")]
pub(super) use shown::PanelState;

#[cfg(feature = "overlay")]
mod shown;
