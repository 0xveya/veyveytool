//! Errors shown in the status line, kept for the event log and for
//! copy-paste diagnostics.

use super::*;
use std::sync::Arc;

/// Errors kept per session, newest last.
const KEEP: usize = 200;

#[derive(Clone)]
pub(super) struct LoggedError {
    /// Unix time in milliseconds, like event rows.
    pub at_ms: i64,
    pub message: SharedString,
    game: SharedString,
}

impl LoggedError {
    /// The text the event log filter matches against.
    pub fn filter_text(&self) -> String {
        format!(
            "{} error {}",
            veyveytool_core::events::clock(self.at_ms),
            self.message
        )
        .to_lowercase()
    }
}

impl Desktop {
    pub(super) fn log_error(&mut self, message: &str) {
        let at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        self.feedback.event_matches = None;
        let game = match (&self.snapshot.game, &self.snapshot.connection) {
            (Some(game), Some(connection)) => format!("{game:?} ({connection})"),
            (Some(game), None) => format!("{game:?} (not attached)"),
            (None, _) => "none".to_owned(),
        };
        let errors = Arc::make_mut(&mut self.feedback.errors);
        if errors.len() == KEEP {
            errors.remove(0);
        }
        errors.push(LoggedError {
            at_ms,
            game: game.into(),
            message: message.to_owned().into(),
        });
    }

    pub(super) fn clear_errors(&mut self) {
        self.feedback.errors = Arc::default();
        self.feedback.event_matches = None;
        if self
            .feedback
            .notification
            .as_ref()
            .is_some_and(|notice| notice.error)
        {
            self.set_status(String::new(), false);
        }
    }

    /// Copy-paste diagnostics for `error`: build, system, game and the
    /// errors before it.
    pub(super) fn diagnostics(&self, error: &LoggedError) -> String {
        use std::fmt::Write as _;
        let provenance = updates::provenance();
        let mut out = String::new();
        let _ = writeln!(out, "veyveytool diagnostics");
        let _ = writeln!(
            out,
            "version: {} (commit {}, kind={}, dirty={})",
            provenance.version,
            provenance.short(),
            provenance.kind,
            provenance.dirty
        );
        let _ = writeln!(
            out,
            "system: {} {}",
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        let _ = writeln!(out, "game: {}", error.game);
        let _ = writeln!(
            out,
            "error at {}: {}",
            veyveytool_core::events::clock(error.at_ms),
            error.message
        );
        let earlier: Vec<_> = self
            .feedback
            .errors
            .iter()
            .rev()
            .filter(|e| e.at_ms < error.at_ms)
            .take(10)
            .collect();
        if !earlier.is_empty() {
            let _ = writeln!(out, "earlier errors:");
            for e in earlier {
                let _ = writeln!(
                    out,
                    "  {} {}",
                    veyveytool_core::events::clock(e.at_ms),
                    e.message
                );
            }
        }
        out
    }

    pub(super) fn copy_diagnostics(&mut self, error: &LoggedError, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.diagnostics(error)));
        self.set_status("Copied diagnostics".into(), false);
        cx.notify();
    }
}
