use super::*;
use veyveytool_core::connection::Process;

impl Desktop {
    pub(super) fn home_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let header = page_header()
            .child(page_title("Home"))
            .child(div().flex_1())
            .child(
                self.button(
                    "edit-pins",
                    if self.ui.editing_pins {
                        "Done"
                    } else {
                        "Customize pins"
                    },
                    Action::EditPins,
                    true,
                    cx,
                )
                .ghost()
                .tooltip("Pinned features appear in the sidebar and get Ctrl+1–9 shortcuts")
                .when(!self.ui.editing_pins, |s| s.icon(icon("pin"))),
            );
        let content = if self.ui.editing_pins {
            self.pins_editor(cx)
        } else {
            let room = f32::from(window.viewport_size().width) - self.sidebar_width(window) - 32.;
            self.home_cards(room >= 820., cx)
        };
        let scroll = self.ui.scrolls.entry("home".into()).or_default().clone();
        column()
            .flex_1()
            .child(header)
            .child(
                div()
                    .id("home-page")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .vertical_scrollbar(&scroll)
                    .child(column().gap_5().p_4().child(content)),
            )
            .into_any_element()
    }

    /// Every feature of the game with its pin switch and place in the sidebar.
    fn pins_editor(&self, cx: &Context<Self>) -> Div {
        let game = self.context().game;
        let rows = Section::ALL
            .into_iter()
            .filter(|section| section.available(game))
            .map(|section| self.pin_row(section, cx));
        card().gap_1().p_2().max_w(px(640.)).children(rows)
    }

    fn pin_row(&self, section: Section, cx: &Context<Self>) -> Div {
        let pinned = self.ui.pins.contains(section);
        row()
            .h(px(44.))
            .gap_3()
            .px_2()
            .rounded_md()
            .hover(|s| s.bg(rgb(HOVER)))
            .child(icon(section_icon(section)))
            .child(label(section.label()).flex_1())
            .child(
                self.icon_button(
                    format!("up-{section:?}"),
                    "arrow-up",
                    "Move up",
                    Action::Pin(PinEdit::Move(section, -1)),
                    pinned,
                    cx,
                )
                .small(),
            )
            .child(
                self.icon_button(
                    format!("down-{section:?}"),
                    "arrow-down",
                    "Move down",
                    Action::Pin(PinEdit::Move(section, 1)),
                    pinned,
                    cx,
                )
                .small(),
            )
            .child(
                Switch::new(SharedString::from(format!("edit-{section:?}")))
                    .small()
                    .accessibility_label(format!("Pin {}", section.label()))
                    .checked(pinned)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action(Action::Pin(PinEdit::Toggle(section)), window, cx)
                    })),
            )
    }

    /// The selected game, with the general tools beside it when `wide`.
    fn home_cards(&self, wide: bool, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .gap_4()
            .items_start()
            .when(!wide, |s| s.flex_col())
            .child(
                column()
                    .flex_1()
                    .when(!wide, |s| s.w_full())
                    .gap_4()
                    .child(self.game_card(cx)),
            )
            .child(
                column()
                    .when(!wide, |s| s.w_full())
                    .gap_4()
                    .when(wide, |s| s.w(px(260.)).flex_shrink_0())
                    .child(self.tools_card(cx)),
            )
    }

    fn game_card(&self, cx: &Context<Self>) -> Div {
        let context = self.context();
        let attached = self.snapshot.connection.is_some();
        let idle = self.practice.pending.is_none();
        let connection_label = self
            .snapshot
            .connection
            .clone()
            .unwrap_or_else(|| "Not attached".into());
        let title = row()
            .gap_3()
            .items_center()
            .child(
                column()
                    .flex_1()
                    .gap_1()
                    .child(
                        label(context.game.to_string())
                            .text_size(px(22.))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(muted(connection_label).text_size(px(12.))),
            )
            .when(!attached, |r| {
                r.child(self.button("choose-game", "Switch game", Action::GamePicker, idle, cx))
            });
        let actions = row()
            .gap_2()
            .child(
                self.button(
                    "continue",
                    format!("Continue {}", context.section.label()),
                    Action::Go(Destination::Tab(Tab::Practice)),
                    true,
                    cx,
                )
                .primary(),
            )
            .child(if attached {
                self.button("detach", "Detach", Action::Detach, idle, cx)
            } else {
                self.button("scan", "Scan", Action::Scan, idle, cx)
                    .icon(icon("refresh"))
                    .tooltip("Scan for a running game to attach")
            });
        let mut game_card = card().p_5().gap_4().child(title).child(actions);
        if attached {
            return game_card;
        }
        let processes = processes_of(&self.snapshot.processes, context.game);
        if self.snapshot.scanned && processes.is_empty() {
            game_card = game_card.child(muted("No matching process found"));
        }
        game_card.children(processes.into_iter().map(|process| {
            let pid = process.pid;
            row()
                .gap_2()
                .child(label(process.label.clone()).flex_1())
                .child(
                    self.button(
                        format!("attach-{pid}"),
                        "Attach",
                        Action::Attach(pid),
                        idle,
                        cx,
                    )
                    .small(),
                )
        }))
    }

    fn tools_card(&self, cx: &Context<Self>) -> Div {
        let game = self.context().game;
        let tools = [Section::AttachOptions, Section::Diagnostics]
            .into_iter()
            .filter(|section| section.available(game))
            .map(|section| {
                div()
                    .id(SharedString::from(format!("tool-feature-{section:?}")))
                    .flex()
                    .flex_col()
                    .p_2()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER)))
                    .role(Role::Button)
                    .aria_label(section.label())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action(Action::Go(Destination::Feature(section)), window, cx)
                    }))
                    .child(label(section.label()))
            });
        card().gap_1().p_2().children(tools)
    }

    pub(super) fn attach_feedback(&self, cx: &Context<Self>) -> AnyElement {
        let processes = processes_of(&self.snapshot.processes, self.context().game);
        let mut view = row()
            .flex_wrap()
            .gap_3()
            .p_3()
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_md();
        if processes.is_empty() {
            view = view.child(muted("No matching process found"));
        }
        for process in processes {
            view = view.child(self.button(
                format!("process-{}", process.pid),
                process.label.clone(),
                Action::Attach(process.pid),
                self.practice.pending.is_none(),
                cx,
            ));
        }
        view.into_any_element()
    }
}

/// The running processes that are `game`, which are the ones it can attach to.
fn processes_of(processes: &[Process], game: Game) -> Vec<&Process> {
    processes.iter().filter(|p| p.game == game).collect()
}

#[cfg(test)]
mod tests {
    use super::{Game, Process, processes_of};

    #[test]
    fn only_processes_of_the_selected_game_can_be_attached() {
        let process = |pid, game| Process {
            pid,
            game,
            label: format!("process {pid}"),
        };
        let running = [
            process(1, Game::EldenRing),
            process(2, Game::DarkSouls3),
            process(3, Game::EldenRing),
        ];
        let pids = |game| -> Vec<u32> {
            let found = processes_of(&running, game);
            found.into_iter().map(|p| p.pid).collect()
        };
        assert_eq!(pids(Game::EldenRing), [1, 3]);
        assert!(pids(Game::DarkSouls1).is_empty());
    }
}
