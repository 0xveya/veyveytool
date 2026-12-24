//! Switching recording on and off, how it goes, and deleting recordings.
use super::*;
use gpui::component::menu::{DropdownMenu as _, PopupMenuItem};
use std::time::Duration;

/// How long the status line names a fight that was just saved.
const NEWS: Duration = Duration::from_secs(8);
/// Movement older than this can be deleted at once, in days.
const OLD: i64 = 30;

/// Something to delete, after asking.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) enum Deletion {
    Fight {
        id: i64,
        number: i64,
    },
    /// Everything about a boss.
    Boss {
        name: String,
        fights: Vec<i64>,
    },
    /// Only where everyone was, frame by frame. All numbers are still there.
    Movement {
        fights: Vec<i64>,
        bytes: u64,
    },
}

impl Deletion {
    fn question(&self) -> String {
        match self {
            Self::Fight { number, .. } => format!("Delete fight #{number}?"),
            Self::Boss { name, fights } => match fights.len() {
                1 => format!("Delete the only fight against {name}?"),
                count => format!("Delete all {count} fights against {name}?"),
            },
            Self::Movement { fights, bytes } => format!(
                "Delete the movement in {} {} ({})? The statistics stay.",
                fights.len(),
                if fights.len() == 1 { "fight" } else { "fights" },
                size(*bytes)
            ),
        }
    }

    pub(super) fn run(&self, fights: &Fights) -> anyhow::Result<()> {
        match self {
            Self::Fight { id, .. } => fights.delete(&[*id]),
            Self::Boss { fights: ids, .. } => fights.delete(ids),
            Self::Movement { fights: ids, .. } => fights.delete_movement(ids),
        }
    }
}

fn size(bytes: u64) -> String {
    match bytes as f64 {
        bytes if bytes >= 1e9 => format!("{:.1} GB", bytes / 1e9),
        bytes if bytes >= 1e7 => format!("{:.0} MB", bytes / 1e6),
        bytes if bytes >= 1e5 => format!("{:.1} MB", bytes / 1e6),
        bytes => format!("{:.0} kB", (bytes / 1e3).ceil()),
    }
}

/// The fights whose movement is stored, and how much room those take.
fn movement<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> Option<Deletion> {
    let mut fights = Vec::new();
    let mut bytes = 0;
    for entry in entries {
        if let Some(movement) = entry.movement {
            fights.push(entry.id);
            bytes += movement;
        }
    }
    (!fights.is_empty()).then_some(Deletion::Movement { fights, bytes })
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Attempt => "attempt",
        Mode::Practice => "practice",
    }
}

/// For fights that are still to come.
fn mode_names(mode: Mode) -> &'static str {
    match mode {
        Mode::Attempt => "attempts",
        Mode::Practice => "practice",
    }
}

fn dot(color: u32, hollow: bool) -> Div {
    div()
        .size(dp(8.))
        .flex_shrink_0()
        .rounded_full()
        .when(hollow, |s| s.border_2().border_color(rgb(color)))
        .when(!hollow, |s| s.bg(rgb(color)))
}

/// A coloured line above the panes.
fn notice(color: u32, text: String) -> Div {
    row()
        .flex_shrink_0()
        .gap_2()
        .px_3()
        .py(dp(6.))
        .rounded_md()
        .bg(rgba((color << 8) | 0x1f))
        .child(label(text).flex_1().text_size(dp(13.)))
}

impl Desktop {
    /// Which boss the page is about.
    pub(in crate::app) fn fights_boss_picker(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let book = self.fights.book.clone()?;
        let boss = book.boss.clone()?;
        let desktop = cx.entity();
        Some(
            Button::new("fights-boss")
                .label(boss.name.clone())
                .accessibility_label(format!("Boss: {}", boss.name))
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    for known in &book.bosses {
                        menu = menu.item(
                            Desktop::menu_action(
                                &desktop,
                                format!("{} · {}", known.name, known.attempts),
                                Action::Fights(Edit::Boss(known.key.clone())),
                            )
                            .checked(known.key == boss.key),
                        );
                    }
                    menu.scrollable(true).max_h(dp(420.))
                })
                .into_any_element(),
        )
    }

    /// The Record button with the other mode beside it, and the menu for
    /// making room.
    pub(in crate::app) fn fights_recording(&self, cx: &Context<Self>) -> Div {
        let status = &self.snapshot.fights;
        let (mark, text, color, tip) = match &status.state {
            State::Off => (
                dot(FAILED, false),
                format!("Record {}", mode_names(status.mode)),
                None,
                "Record every boss fight from now on",
            ),
            State::NoGame | State::Waiting => (
                dot(LEFT, true),
                format!("Waiting · {}", mode_names(status.mode)),
                Some(LEFT),
                "Stop recording",
            ),
            State::Recording { since, .. } => (
                dot(FAILED, false),
                format!("Recording · {}", passed(*since)),
                Some(FAILED),
                "Stop recording",
            ),
        };
        let other = match status.mode {
            Mode::Attempt => "Switch to practice, which never fails",
            Mode::Practice => "Switch to attempts",
        };
        let idle = self.practice.pending.is_none();
        let button = row()
            .flex_shrink_0()
            .rounded_md()
            .border_1()
            .border_color(color.map_or(rgb(BORDER), |color| rgba((color << 8) | 0x90)))
            .bg(color.map_or(rgb(SURFACE), |color| rgba((color << 8) | 0x1c)))
            .child(
                Button::new("fights-record")
                    .ghost()
                    .disabled(!idle)
                    .accessibility_label(text.clone())
                    .tooltip(tip)
                    .child(row().gap_2().child(mark).child(text))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action(Action::Fights(Edit::Record), window, cx);
                    })),
            )
            .child(div().w(px(1.)).h(dp(18.)).bg(rgb(BORDER)))
            .child(self.icon_button(
                "fights-mode",
                "repeat",
                other,
                Action::Fights(Edit::SwitchMode),
                idle,
                cx,
            ));
        row()
            .flex_shrink_0()
            .gap_2()
            .child(button)
            .children(self.fights_storage_menu(cx))
    }

    fn fights_storage_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let book = self.fights.book.clone()?;
        let boss = book.boss.clone()?;
        let desktop = cx.entity();
        let now = jiff::Timestamp::now().as_millisecond();
        let is_old = move |entry: &&Entry| now - entry.began_at > OLD * 86_400_000;
        let everything = Deletion::Boss {
            name: boss.name.clone(),
            fights: book.entries.iter().map(|entry| entry.id).collect(),
        };
        let choices = [
            (
                format!("Delete movement against this boss older than {OLD} days…"),
                movement(book.entries.iter().filter(is_old)),
            ),
            (
                "Delete all movement against this boss…".to_owned(),
                movement(&book.entries),
            ),
            (
                "Delete all fights against this boss…".to_owned(),
                Some(everything),
            ),
        ];
        let (total, moved) = book.size;
        Some(
            Button::new("fights-storage")
                .ghost()
                .icon(icon("more"))
                .accessibility_label("Recordings on disk")
                .tooltip("Recordings on disk")
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                    menu = menu
                        .item(
                            PopupMenuItem::new(if moved > 0 {
                                format!(
                                    "All recordings: {}, {} of it movement",
                                    size(total),
                                    size(moved)
                                )
                            } else {
                                format!("All recordings: {}", size(total))
                            })
                            .disabled(true),
                        )
                        .separator();
                    for (text, deletion) in &choices {
                        menu = menu.item(match deletion {
                            Some(deletion) => Desktop::menu_action(
                                &desktop,
                                text.clone(),
                                Action::Fights(Edit::Ask(deletion.clone())),
                            ),
                            None => PopupMenuItem::new(text.clone()).disabled(true),
                        });
                    }
                    menu
                })
                .into_any_element(),
        )
    }

    /// What needs an answer or attention, above the panes.
    pub(in crate::app) fn fights_notices(&self, cx: &Context<Self>) -> Vec<Div> {
        let mut notices = Vec::new();
        if let Some(problem) = self.snapshot.fights.problem() {
            notices.push(
                notice(LEFT, problem.clone()).child(
                    self.button(
                        "fights-retry",
                        "Retry",
                        Action::Fights(Edit::Retry),
                        self.practice.pending.is_none(),
                        cx,
                    )
                    .small(),
                ),
            );
        }
        notices.extend(self.fights_question(cx));
        notices
    }

    /// Whether something should really be deleted.
    pub(super) fn fights_question(&self, cx: &Context<Self>) -> Option<Div> {
        let deletion = self.fights.asked.as_ref()?;
        Some(
            notice(FAILED, deletion.question())
                .child(
                    self.button(
                        "fights-delete",
                        "Delete",
                        Action::Fights(Edit::Delete),
                        true,
                        cx,
                    )
                    .small()
                    .danger(),
                )
                .child(
                    self.button(
                        "fights-keep",
                        "Cancel",
                        Action::Fights(Edit::KeepAll),
                        true,
                        cx,
                    )
                    .small()
                    .ghost(),
                ),
        )
    }

    /// How recording goes, for the status line of every page. `None` while
    /// there is nothing to say.
    pub(in crate::app) fn fights_status(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let status = &self.snapshot.fights;
        let mode = mode_name(status.mode);
        let (mark, text) = if let Some(problem) = status.problem() {
            (dot(LEFT, false), problem.clone())
        } else {
            let saved = status
                .saved
                .as_ref()
                .filter(|saved| saved.at.elapsed() < NEWS);
            match (&status.state, saved) {
                (State::Recording { boss, since }, _) => {
                    let boss = boss.as_deref().unwrap_or("Boss fight");
                    (
                        dot(FAILED, false),
                        format!("Recording · {boss} · {mode} · {}", passed(*since)),
                    )
                }
                (State::Off, None) => {
                    let boss = status.missed.as_ref()?;
                    (dot(MUTED, true), format!("Not recording · {boss}"))
                }
                (_, Some(saved)) => (
                    dot(KILLED, false),
                    format!(
                        "Saved #{} · {} · {}",
                        saved.number,
                        saved.boss_name,
                        mode_name(saved.mode)
                    ),
                ),
                (State::Waiting, None) => (
                    dot(LEFT, true),
                    format!("Waiting for a boss · {}", mode_names(status.mode)),
                ),
                (State::NoGame, None) => (
                    dot(LEFT, true),
                    format!("Waiting for Elden Ring · {}", mode_names(status.mode)),
                ),
            }
        };
        Some(
            row()
                .id("fights-status")
                .h(dp(26.))
                .flex_shrink_0()
                .px_4()
                .gap_2()
                .border_t_1()
                .border_color(rgb(BORDER))
                .text_size(dp(12.))
                .text_color(rgb(MUTED))
                .cursor_pointer()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.action(Action::Fights(Edit::ShowPage), window, cx);
                }))
                .child(mark)
                .child(label(text).flex_1().truncate())
                .into_any_element(),
        )
    }
}

/// Redraw every second while something on screen depends on the time: how long
/// the fight has been recorded for, and the notice that one was saved. Nothing
/// else reports these changes.
pub(in crate::app) fn keep_time(cx: &mut Context<Desktop>) {
    const SECOND: Duration = Duration::from_secs(1);
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(SECOND).await;
            let kept = this.update(cx, |this, cx| {
                let mut changed = false;
                if let Some(mock) = &this.mock {
                    let fights = mock.fights();
                    changed = this.snapshot.fights != fights;
                    this.snapshot.fights = fights;
                }
                let status = &this.snapshot.fights;
                let news = status.saved.as_ref();
                if changed
                    || matches!(status.state, State::Recording { .. })
                    || news.is_some_and(|saved| saved.at.elapsed() < NEWS + SECOND * 2)
                {
                    cx.notify();
                }
            });
            if kept.is_err() {
                break;
            }
        }
    })
    .detach();
}

fn passed(since: Instant) -> String {
    clock(since.elapsed().as_secs() * 10_000_000)
}
