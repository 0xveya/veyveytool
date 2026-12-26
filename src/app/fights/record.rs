//! Switching recording on and off, how it goes, and deleting recordings.
use super::*;
use gpui::component::menu::{DropdownMenu as _, PopupMenuItem};
use std::{
    sync::mpsc::{SyncSender, sync_channel},
    time::Duration,
};
use veyveytool_core::route::game_id;
use veyveytool_saves::Answer;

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
    /// One without any fights.
    Category {
        id: i64,
        name: String,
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
            Self::Category { name, .. } => format!("Delete the category {name}?"),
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
            Self::Category { id, .. } => fights.delete_category(*id),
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
    pub(in crate::app) fn fights_boss_picker(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let book = self.fights.book.clone()?;
        let key = book.boss.as_ref().map(|boss| &boss.key);
        let shown = key.and_then(|key| self.fights.boss_keys.iter().position(|it| it == key));
        let choices = self.fights.bosses.clone();
        let target = (context, widgets::Selection::FoughtBoss);
        let picker = self.select(target, choices, shown, "Boss", window, cx);
        let mut room = div().w(dp(260.)).min_w(dp(140.)).child(picker);
        // Long before the category does.
        room.style().flex_shrink = Some(100.);
        Some(room)
    }

    /// Shows the boss at a place in the list of all of them.
    pub(in crate::app) fn choose_fought_boss(
        &mut self,
        place: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(key) = self.fights.boss_keys.get(place).cloned() {
            self.edit_fights(Edit::Boss(key), window, cx);
        }
    }

    /// The Record button with the other mode beside it, and the menu for
    /// making room.
    pub(in crate::app) fn fights_recording(&self, cx: &Context<Self>) -> Div {
        let status = &self.snapshot.fights;
        let category = self.fights.other_category(status).map(str::to_owned);
        let mode = mode_names(status.mode);
        let (mark, text, color, tip) = match &status.state {
            State::Off => (
                dot(BAD.get(), false),
                format!("Record {mode}"),
                None,
                "Record every boss fight from now on",
            ),
            State::NoGame | State::Waiting => (
                dot(WARNING.get(), true),
                format!("Waiting · {mode}"),
                Some(WARNING.get()),
                "Stop recording",
            ),
            State::Recording { since, .. } => (
                dot(BAD.get(), false),
                format!("Recording · {}", passed(*since)),
                Some(BAD.get()),
                "Stop recording",
            ),
        };
        let other = match status.mode {
            Mode::Attempt => "Switch to practice, which never fails",
            Mode::Practice => "Switch to attempts",
        };
        let idle = self.practice.pending.is_none();
        let button =
            row()
                .flex_shrink_0()
                .rounded_md()
                .border_1()
                .border_color(color.map_or(BORDER.rgb(), |color| rgba((color << 8) | 0x90)))
                .bg(color.map_or(SURFACE.rgb(), |color| rgba((color << 8) | 0x1c)))
                .child(
                    Button::new("fights-record")
                        .ghost()
                        .disabled(!idle)
                        .accessibility_label(match &category {
                            Some(category) => format!("{text} · {category}"),
                            None => text.clone(),
                        })
                        .tooltip(tip)
                        .child(
                            row().gap_2().child(mark).child(text).children(
                                category.map(|name| muted(name).max_w(dp(110.)).truncate()),
                            ),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.action(Action::Fights(Edit::Record), window, cx);
                        })),
                )
                .child(div().w(px(1.)).h(dp(18.)).bg(BORDER.rgb()))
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
        let shown = self.fights.shown_categories();
        let is_shown = |entry: &&Entry| shown.contains(&entry.category);
        let names: Vec<&str> = shown
            .iter()
            .filter_map(|id| self.fights.category_name(*id))
            .collect();
        let in_shown = (book.entries.iter().any(|entry| !is_shown(&entry))).then(|| {
            (
                format!(
                    "Delete movement against this boss in {}…",
                    names.join(" and ")
                ),
                movement(book.entries.iter().filter(is_shown)),
            )
        });
        let mut choices = vec![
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
        // From the least to the most.
        choices.splice(1..1, in_shown);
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
                notice(WARNING.get(), problem.clone()).child(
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
            notice(BAD.get(), deletion.question())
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
            (dot(WARNING.get(), false), problem.clone())
        } else {
            let saved = status
                .saved
                .as_ref()
                .filter(|saved| saved.at.elapsed() < NEWS);
            match (&status.state, saved) {
                (State::Recording { boss, since }, _) => {
                    let boss = boss.as_deref().unwrap_or("Boss fight");
                    (
                        dot(BAD.get(), false),
                        format!("Recording · {boss} · {mode} · {}", passed(*since)),
                    )
                }
                (State::Off, None) => {
                    let boss = status.missed.as_ref()?;
                    (dot(MUTED.get(), true), format!("Not recording · {boss}"))
                }
                (_, Some(saved)) => (
                    dot(GOOD.get(), false),
                    format!(
                        "Saved #{} · {} · {}",
                        saved.number,
                        saved.boss_name,
                        mode_name(saved.mode)
                    ),
                ),
                (State::Waiting, None) => (
                    dot(WARNING.get(), true),
                    format!("Waiting for a boss · {}", mode_names(status.mode)),
                ),
                (State::NoGame, None) => (
                    dot(WARNING.get(), true),
                    format!("Waiting for Elden Ring · {}", mode_names(status.mode)),
                ),
            }
        };
        Some(
            row()
                .id("fights-status")
                .role(Role::Button)
                .aria_label(text.clone())
                .h(dp(26.))
                .flex_shrink_0()
                .px_4()
                .gap_2()
                .border_t_1()
                .border_color(BORDER.rgb())
                .text_size(dp(12.))
                .text_color(MUTED.rgb())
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

impl Desktop {
    /// Do what a hotkey for recording is for. The game's side does it, and
    /// [`Self::announce_recording`] says how it went.
    pub(in crate::app) fn quick_record(
        &mut self,
        value: Option<&str>,
        reply: Option<SyncSender<Answer>>,
        cx: &mut Context<Self>,
    ) {
        use veyveytool_core::fights::hotkey;
        let attached =
            self.snapshot.game == Some(hotkey::GAME) && self.snapshot.connection.is_some();
        let failed = if self.mock.is_some() {
            match hotkey::parse(value, &self.snapshot.fights) {
                Ok(action) => {
                    if let Some(action) = action {
                        self.request(Request::Fights(action));
                    }
                    None
                }
                Err(error) => Some(format!("{error:#}")),
            }
        } else if attached {
            let sent = self.client.send(Request::External {
                command: veyveytool_core::ipc::Command {
                    game: game_id(hotkey::GAME).into(),
                    pid: None,
                    name: hotkey::COMMAND.into(),
                    value: value.map(ToOwned::to_owned),
                },
                reply: reply.clone().unwrap_or_else(|| sync_channel(1).0),
                cancelled: Default::default(),
                deadline: Instant::now() + Duration::from_secs(2),
            });
            match sent {
                Ok(()) => return,
                Err(error) => Some(format!("{error:#}")),
            }
        } else {
            Some("Attach to Elden Ring to record fights".into())
        };
        if let Some(reply) = reply {
            let _ = reply.try_send(match &failed {
                Some(problem) => Err(problem.clone()),
                None => Ok(hotkey::announcement(&self.snapshot.fights).0),
            });
        }
        self.announce_recording(failed, cx);
    }

    /// Say how recording goes after a hotkey, also to someone who only sees the
    /// game. `failed` is why the hotkey couldn't do anything.
    pub(in crate::app) fn announce_recording(
        &mut self,
        failed: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let (text, is_error) = match failed {
            Some(problem) => (problem, true),
            None => veyveytool_core::fights::hotkey::announcement(&self.snapshot.fights),
        };
        self.set_status(text.clone(), is_error);
        if self.hotkeys.config.on_screen {
            self.show_osd("bars", text, is_error, cx);
        }
        cx.notify();
    }
}

fn passed(since: Instant) -> String {
    clock(since.elapsed().as_secs() * 10_000_000)
}
