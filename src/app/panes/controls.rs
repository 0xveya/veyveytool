//! The commands of a feature: switches, values and buttons.
use super::*;

/// A command with what's shown and typed for it.
struct ControlRow<'a> {
    context: FeatureContext,
    index: usize,
    command: &'a Command,
    value: &'a str,
    draft: String,
    ready: bool,
}

impl Desktop {
    pub(super) fn controls_view(
        &mut self,
        context: FeatureContext,
        kind: ControlPane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let feature = self.workspace.ensure(context);
        let filter = feature.filter.to_lowercase();
        let inputs = feature.inputs.clone();
        let ready = self.controls_ready(context);
        let values = self
            .snapshot
            .values
            .iter()
            .find(|(s, _)| *s == context.section)
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        let mut content = column().px_3().py_1();
        let mut rows = Vec::new();
        // One-shot actions (Die, Rest, Kill…) read best as named buttons.
        let mut units = Vec::new();
        for (index, command) in catalog::controls(context.game, context.section)
            .iter()
            .enumerate()
        {
            let name = command.to_string();
            if !control_visible(kind, command) || !name.to_lowercase().contains(&filter) {
                continue;
            }
            let value = values
                .get(index)
                .and_then(|v| v.clone())
                .unwrap_or_default();
            if matches!(command, Command::Unit(_)) {
                units.push(
                    self.button(
                        format!("unit-{index}"),
                        name,
                        Action::Control(context, index, false),
                        ready,
                        cx,
                    )
                    .when_some(self.landing_color(context, Some(index)), |s, color| {
                        s.border_2().border_color(color)
                    }),
                );
                continue;
            }
            let draft = inputs.get(index).cloned().unwrap_or_default();
            let control = ControlRow {
                context,
                index,
                command,
                value: &value,
                draft,
                ready,
            };
            rows.push(self.control_row(control, window, cx));
        }
        let is_empty = units.is_empty() && rows.is_empty();
        if !units.is_empty() {
            content = content.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
                    .children(units),
            );
        }
        let shows_covenant = kind == ControlPane::Stats
            && context.section == Section::Player
            && context.game == Game::DarkSouls2
            && filter.is_empty();
        content = content.children(rows);
        if shows_covenant {
            content = content.child(self.covenant_row(context, ready, window, cx));
        } else if is_empty {
            content = content.child(if filter.is_empty() {
                muted("No controls in this pane.").into_any_element()
            } else {
                self.no_matches(context, Field::Filter, cx)
            });
        }
        if context.game == Game::DarkSouls1 {
            content = self.append_ds1_controls(content, context, kind, window, cx);
        }
        let scroll = self
            .ui
            .scrolls
            .entry(format!("controls-{context:?}-{kind:?}"))
            .or_default()
            .clone();
        div()
            .id(SharedString::from(format!("controls-scroll-{kind:?}")))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .vertical_scrollbar(&scroll)
            .child(content)
            .into_any_element()
    }

    fn controls_ready(&self, context: FeatureContext) -> bool {
        self.practice.pending.is_none()
            && (context.game != Game::DarkSouls1 || self.snapshot.ds1_ready)
            && (context.game != Game::DarkSouls1
                || context.section != Section::Target
                || self.snapshot.ds1_settings.target_polling && self.snapshot.target.is_some())
            && (context.section == Section::AttachOptions
                || self.snapshot.connection.is_some() && self.snapshot.game == Some(context.game))
    }

    fn control_copy_button(
        &self,
        context: FeatureContext,
        index: usize,
        command: &Command,
        name: &str,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if context.section == Section::AttachOptions {
            return None;
        }
        let key = command.key().filter(|key| {
            veyveytool_core::game::commands(context.game)
                .get_command(key)
                .is_some()
        })?;
        let button = self
            .button(
                format!("copy-{index}"),
                "",
                Action::Go(Destination::Copy(search::cli(
                    context.game,
                    key,
                    veyveytool_core::action::template_value(command),
                ))),
                true,
                cx,
            )
            .ghost()
            .xsmall()
            .icon(icon("terminal").size(dp(16.)))
            // Hidden until hover, so keep it out of the Tab order;
            // the palette's > commands cover keyboard use.
            .tab_stop(false)
            .accessibility_label(format!("Copy {name} CLI command"))
            .tooltip("Copy CLI command");
        // Secondary: only shown while the row is hovered.
        // A zero-width anchor keeps the hidden button from taking
        // label space; the button floats just after the name.
        Some(
            div().relative().w(dp(0.)).h(dp(0.)).flex_shrink_0().child(
                div()
                    .absolute()
                    .left(dp(-4.))
                    .top(dp(-10.))
                    .opacity(0.)
                    .group_hover("control-row", |s| s.opacity(1.))
                    .child(button),
            ),
        )
    }

    fn control_row(
        &mut self,
        control: ControlRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let ControlRow {
            context,
            index,
            command,
            value,
            ready,
            ..
        } = control;
        let name = command.to_string();
        let copy = self.control_copy_button(context, index, command, &name, cx);
        let mut line = div()
            .group("control-row")
            .relative()
            .flex_shrink_0()
            .min_h(dp(ROW_HEIGHT))
            .py(dp(6.))
            .flex()
            .flex_col()
            .justify_center()
            .border_b_1()
            .border_color(rgb(DIVIDER));
        if let Some(color) = self.landing_color(context, Some(index)) {
            line = line.child(
                div()
                    .absolute()
                    .inset_0()
                    .border_2()
                    .rounded_md()
                    .border_color(color),
            );
        }
        // Every row reads the same way: name [copy] … control.
        let title = row()
            .flex_1()
            .min_w(dp(72.))
            .gap_2()
            .child(label(name.clone()).truncate())
            .children(copy);
        if matches!(command, Command::Toggle(_)) {
            let action = Action::Control(context, index, false);
            return line.child(
                row().gap_2().child(title).child(
                    scale::switch(SharedString::from(format!("toggle-{index}")))
                        .accessibility_label(name)
                        .checked(value == "On")
                        .disabled(!ready)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.action(action.clone(), window, cx)
                        })),
                ),
            );
        }
        let field = self.control_field(control, &name, window, cx);
        line.child(
            row()
                .flex_wrap()
                .gap_x_3()
                .gap_y_1()
                .child(title)
                .child(field),
        )
    }

    fn control_field(
        &mut self,
        ControlRow {
            context,
            index,
            command,
            value,
            draft,
            ready,
        }: ControlRow,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let dirty = !draft.trim().is_empty();
        let input = self
            .input(
                context,
                Field::Control(index),
                draft,
                veyveytool_core::connection::input_label(command),
                window,
                cx,
            )
            .disabled(!ready);
        // The live value doubles as the placeholder, so the field shows
        // what is in game until you type a replacement.
        let hint: SharedString = if value.is_empty() {
            veyveytool_core::connection::input_label(command).into()
        } else {
            value.to_owned().into()
        };
        let key = self.field_key(context, Field::Control(index), window);
        if let Some(entry) = self.ui.inputs.get_mut(&key)
            && entry.placeholder != hint
        {
            entry.placeholder = hint.clone();
            entry
                .state
                .update(cx, |state, cx| state.set_placeholder(hint, window, cx));
        }
        let stat = matches!(command, Command::Stat(_));
        let step = |this: &Self, id: String, glyph: &'static str, amount: i32, what: &str| {
            this.button(id, "", Action::Increment(context, index, amount), ready, cx)
                .small()
                .icon(icon(glyph).size(dp(14.)))
                .accessibility_label(format!("{what} {name}"))
        };
        // Enter applies; once there is a draft a check button appears
        // inside the field, so the row never reserves or shifts space.
        let input =
            input
                .small()
                .when(stat, |input| input.text_center())
                .when(dirty && ready, |input| {
                    input.suffix(
                        self.button(
                            format!("apply-{index}"),
                            "",
                            Action::Control(context, index, false),
                            true,
                            cx,
                        )
                        .ghost()
                        .xsmall()
                        .icon(
                            icon("check")
                                .size(dp(14.))
                                .text_color(rgb(self.ui.appearance.accent())),
                        )
                        .accessibility_label(format!("Apply {name}"))
                        .tooltip("Apply · Enter"),
                    )
                });
        let mut line = row()
            .ml_auto()
            .gap_1()
            .when(stat, |s| s.flex_shrink_0())
            .when(!stat, |s| s.flex_1().min_w(dp(120.)).max_w(dp(340.)))
            .when(stat, |s| {
                s.child(step(self, format!("dec-{index}"), "remove", -1, "Decrease"))
            })
            .child(
                div()
                    .when(stat, |s| s.w(dp(72.)))
                    .when(!stat, |s| s.flex_1().min_w(dp(80.)))
                    .child(input),
            )
            .when(stat, |s| {
                s.child(step(self, format!("inc-{index}"), "add", 1, "Increase"))
            });
        if matches!(command, Command::Option(_)) && (dirty || !value.eq_ignore_ascii_case("off")) {
            line = line.child(
                self.button(
                    format!("off-{index}"),
                    "Off",
                    Action::Control(context, index, true),
                    ready,
                    cx,
                )
                .small(),
            );
        }
        line
    }

    fn covenant_row(
        &mut self,
        context: FeatureContext,
        ready: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let choices = (0u8..)
            .map_while(|v| {
                veyveytool_core::game::darksouls2::covenant::CovenantKind::try_from(v).ok()
            })
            .map(|v| v.to_string())
            .collect();

        column().gap_2().py_2().child(label("Covenant")).child(
            self.select(
                (context, Selection::Covenant),
                choices,
                self.snapshot.covenant.map(usize::from),
                "Choose covenant",
                window,
                cx,
            )
            .disabled(!ready),
        )
    }

    /// What DS1 has besides its commands: event flags by id, the soul level and
    /// where the player stands.
    fn append_ds1_controls(
        &mut self,
        mut content: Div,
        context: FeatureContext,
        kind: ControlPane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if context.section == Section::Events && kind == ControlPane::Actions {
            let ready = self.controls_ready(context);
            let event_id = self.workspace.ensure(context).event_id.clone();
            content = content
                .child(label("Event flag ID"))
                .child(self.input(
                    context,
                    Field::EventId,
                    event_id,
                    "Unsigned event ID",
                    window,
                    cx,
                ))
                .child(
                    row()
                        .flex_wrap()
                        .gap_2()
                        .child(self.button(
                            "event-read",
                            "Read flag",
                            Action::EventRead(context),
                            ready,
                            cx,
                        ))
                        .child(self.button(
                            "event-set",
                            "Set ON",
                            Action::EventWrite(context, true),
                            ready,
                            cx,
                        ))
                        .child(self.button(
                            "event-clear",
                            "Set OFF",
                            Action::EventWrite(context, false),
                            ready,
                            cx,
                        )),
                );
            if let Some((id, value)) = self.snapshot.ds1_event {
                content = content.child(muted(format!(
                    "Flag {id}: {}",
                    if value { "ON" } else { "OFF" }
                )));
            }
        }
        if context.section == Section::Player {
            if kind == ControlPane::Stats
                && let Some(level) = self.snapshot.ds1_soul_level
            {
                content = content.child(muted(format!("Soul level: {level}")));
            }
            if kind == ControlPane::Actions
                && let Some(position) = self.snapshot.ds1_position
            {
                content = content.child(muted(format_ds1_position(
                    position.coords,
                    position.angle,
                    position.block,
                )));
            }
        }
        content
    }
}

fn control_visible(kind: ControlPane, command: &Command) -> bool {
    match kind {
        ControlPane::Modifiers => matches!(command, Command::Toggle(_)),
        ControlPane::Stats => matches!(command, Command::Stat(_)),
        ControlPane::Actions => !matches!(command, Command::Toggle(_) | Command::Stat(_)),
        _ => false,
    }
}

fn format_ds1_position(coords: [f32; 3], angle: f32, block: u32) -> String {
    let map = block.to_be_bytes();
    let map_name = veyveytool_names::map_bytes(veyveytool_names::Game::DarkSoulsRemastered, map)
        .map_or_else(
            || format!("m{:02}_{:02}_{:02}_{:02}", map[0], map[1], map[2], map[3]),
            str::to_owned,
        );
    format!(
        "Position: {:.2}, {:.2}, {:.2} · Angle {:.2} · {map_name}",
        coords[0], coords[1], coords[2], angle,
    )
}

#[cfg(test)]
mod tests {
    use super::{ControlPane, catalog, control_visible, format_ds1_position};
    use veyveytool_core::{domain::Section, game::GAMES};

    #[test]
    fn format_ds1_position_falls_back_to_map_code_for_unknown_block() {
        let block = u32::from_be_bytes([99, 1, 2, 3]);
        assert_eq!(
            format_ds1_position([1.5, -2.25, 3.0], 0.75, block),
            "Position: 1.50, -2.25, 3.00 · Angle 0.75 · m99_01_02_03"
        );
    }

    #[test]
    fn every_control_is_in_one_pane() {
        let panes = [
            ControlPane::Modifiers,
            ControlPane::Stats,
            ControlPane::Actions,
        ];
        for game in GAMES {
            for command in (Section::ALL.into_iter()).flat_map(|s| catalog::controls(game, s)) {
                let shown = panes.iter().filter(|pane| control_visible(**pane, command));
                assert_eq!(shown.count(), 1, "{game}: {command}");
            }
        }
    }
}
