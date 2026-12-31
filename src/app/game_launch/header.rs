//! Header controls for the picked game: one obvious action at a time.
//!
//! - Not running: primary split `▶ Start | ⌄` button (+ quiet Attach icon).
//! - Starting: clickable spinner + `"Starting…"` button (click cancels).
//! - Running, not attached: primary `Attach` button (+ quiet Stop icon).
//! - Attached: `Detach` button + quiet Stop icon.

use super::{LaunchAction, PopoverAnchor};
use crate::app::*;
use gpui::component::{popover::Popover, spinner::Spinner};
use veyveytool_core::launch::{LaunchGame, Phase};

impl Desktop {
    pub(in crate::app) fn header_game_controls(
        &mut self,
        game: Game,
        small: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_attached = self.snapshot.connection.is_some();
        let is_idle = self.practice.pending.is_none();
        let prefix = if small { "home" } else { "practice" };

        let Some(target) = LaunchGame::from_practice_game(game) else {
            return row().flex_shrink_0().gap_1().child(
                self.button(
                    format!("{prefix}-scan"),
                    if is_attached { "Detach" } else { "Attach" },
                    if is_attached {
                        Action::Detach
                    } else {
                        Action::AttachRunning
                    },
                    is_idle,
                    cx,
                )
                .when(small, Button::small),
            );
        };

        let launch = &self.snapshot.launch;
        let is_this = launch.game == Some(target);
        let is_busy = is_this && launch.phase.is_busy();
        let has_running = launch.running_games.contains(&target)
            || (is_this && launch.phase == Phase::Running)
            || !views::processes_of(&self.snapshot.processes, game).is_empty();

        if is_attached {
            return row()
                .flex_shrink_0()
                .gap_1()
                .child(
                    self.button(
                        format!("{prefix}-detach"),
                        "Detach",
                        Action::Detach,
                        is_idle,
                        cx,
                    )
                    .when(small, Button::small)
                    .accessibility_label("Detach"),
                )
                .child(
                    self.icon_button(
                        format!("{prefix}-stop"),
                        "stop",
                        format!("Stop {}", target.label()),
                        Action::Launch(LaunchAction::Stop(target)),
                        true,
                        cx,
                    )
                    .when(small, Button::small),
                );
        }

        if is_busy {
            return row().flex_shrink_0().gap_1().child(
                Button::new(SharedString::from(format!("{prefix}-starting")))
                    .primary()
                    .when(small, Button::small)
                    .tooltip("Cancel starting")
                    .accessibility_label(format!("Cancel starting {}", target.label()))
                    .child(
                        row()
                            .gap_1p5()
                            .child(Spinner::new().xsmall())
                            .child("Starting…"),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action(Action::Launch(LaunchAction::Stop(target)), window, cx);
                    })),
            );
        }

        if has_running {
            return row()
                .flex_shrink_0()
                .gap_1()
                .child(
                    self.button(
                        format!("{prefix}-attach"),
                        "Attach",
                        Action::AttachRunning,
                        is_idle,
                        cx,
                    )
                    .primary()
                    .icon(icon("refresh"))
                    .when(small, Button::small)
                    .accessibility_label("Attach"),
                )
                .child(
                    self.icon_button(
                        format!("{prefix}-stop"),
                        "stop",
                        format!("Stop {}", target.label()),
                        Action::Launch(LaunchAction::Stop(target)),
                        true,
                        cx,
                    )
                    .when(small, Button::small),
                );
        }

        let can_start = self.can_launch(target);
        let popover_open = self
            .game_launch
            .is_popover_open(PopoverAnchor::Header, target);
        let content = popover_open.then(|| self.launch_popover_content(target, false, window, cx));
        let desktop = cx.entity();

        let start = self
            .button(
                format!("{prefix}-start"),
                "Start",
                Action::Launch(LaunchAction::Start {
                    game: target,
                    ignore_missing: false,
                }),
                can_start,
                cx,
            )
            .primary()
            .icon(icon("play"))
            .rounded_r_none()
            .when(small, Button::small)
            .tooltip(if can_start {
                format!("Start {}", target.label())
            } else {
                format!(
                    "{} not found — choose executable in options",
                    target.label()
                )
            });

        let caret = Button::new(SharedString::from(format!("{prefix}-launch-opts")))
            .primary()
            .when(small, Button::small)
            .rounded_l_none()
            .border_l_1()
            .border_color(BG.alpha(0x38))
            .dropdown_caret(true)
            .accessibility_label("Launch options")
            .tooltip("Launch options");

        let split = row().flex_shrink_0().gap_0().child(start).child(
            Popover::new(SharedString::from(format!("{prefix}-launch-popover")))
                .anchor(Anchor::TopRight)
                .trigger(caret)
                .trigger_style(StyleRefinement::default().flex_shrink_0())
                .open(popover_open)
                .on_open_change(move |open, window, cx| {
                    let open = *open;
                    desktop.update(cx, |this, cx| {
                        this.action(
                            Action::Launch(LaunchAction::SetPopover {
                                anchor: PopoverAnchor::Header,
                                game: target,
                                open,
                            }),
                            window,
                            cx,
                        );
                    });
                })
                .p_0()
                .children(content),
        );

        let attach_icon = self
            .icon_button(
                format!("{prefix}-scan-icon"),
                "refresh",
                "Attach to a running game",
                Action::AttachRunning,
                is_idle,
                cx,
            )
            .when(small, Button::small);

        row()
            .flex_shrink_0()
            .gap_1()
            .child(split)
            .child(attach_icon)
    }
}
