//! The commands of a feature: switches, values and buttons.
use super::*;

/// A command with its value in the game.
pub(super) struct Shown {
    pub(super) index: usize,
    pub(super) command: &'static Command,
    pub(super) value: String,
}

/// A command with what's shown and typed for it.
struct ControlRow<'a> {
    context: FeatureContext,
    index: usize,
    command: &'a Command,
    value: &'a str,
    draft: String,
    ready: bool,
}

/// Which panes of a feature are shown together. What has no pane of its own is
/// in another one, so nothing is out of reach in older layouts and workspaces.
#[derive(Clone, Copy)]
struct Beside {
    values: bool,
    actions: bool,
}

impl Desktop {
    fn panes_beside(&mut self, context: FeatureContext, scope: Scope) -> Beside {
        let panes: Vec<_> = match scope {
            Scope::Custom(id) => (self.workspaces.store.get(id))
                .and_then(|workspace| workspace.layout.as_ref())
                .map(|layout| layout.values())
                .unwrap_or_default()
                .into_iter()
                .filter_map(Slot::context)
                .filter(|(other, _)| *other == context)
                .map(|(_, pane)| pane)
                .collect(),
            Scope::Feature(_) => (self.absent_panes(context).into_iter())
                .chain(
                    (self.workspace.ensure(context).layout.as_ref())
                        .map(|layout| layout.values())
                        .unwrap_or_default(),
                )
                .collect(),
        };
        Beside {
            values: panes.contains(&Pane::Control(ControlPane::Values)),
            actions: panes.contains(&Pane::Control(ControlPane::Actions)),
        }
    }

    /// Whether this pane is the one to say that the filter finds nothing: on a
    /// page only its first pane, and only if no other one has a match.
    fn says_no_matches(
        &mut self,
        context: FeatureContext,
        kind: ControlPane,
        scope: Scope,
    ) -> bool {
        if matches!(scope, Scope::Custom(_)) {
            return true;
        }
        let feature = self.workspace.ensure(context);
        let panes = feature.layout.as_ref().map(Layout::values);
        let first = panes.is_none_or(|panes| {
            !panes.contains(&Pane::Control(kind)) || panes.first() == Some(&Pane::Control(kind))
        });
        let filter = feature.filter.trim().to_lowercase();
        let all = catalog::controls(context.game, context.section).iter();
        let all = all.enumerate().map(|(index, command)| Shown {
            index,
            command,
            value: String::new(),
        });
        first && matching(context.section, all.collect(), &filter).is_empty()
    }

    pub(super) fn controls_view(
        &mut self,
        context: FeatureContext,
        kind: ControlPane,
        scope: Scope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let beside = self.panes_beside(context, scope);
        let feature = self.workspace.ensure(context);
        let filter = feature.filter.trim().to_lowercase();
        let inputs = feature.inputs.clone();
        let ready = self.controls_ready(context);
        let values = (self.snapshot.values.iter())
            .find(|(section, _)| *section == context.section)
            .map(|(_, values)| values.clone())
            .unwrap_or_default();
        let shown: Vec<Shown> = (catalog::controls(context.game, context.section).iter())
            .enumerate()
            .filter(|(_, command)| control_visible(kind, command, context.section, beside))
            .map(|(index, command)| Shown {
                index,
                command,
                value: values.get(index).cloned().flatten().unwrap_or_default(),
            })
            .collect();
        let shown = matching(context.section, shown, &filter);
        let (tiles, rows): (Vec<_>, Vec<_>) = (shown.into_iter())
            .partition(|shown| matches!(shown.command, Command::Toggle(_) | Command::Unit(_)));
        let is_empty = tiles.is_empty() && rows.is_empty();
        let width = self.pane_width(scope, Slot::pane(context, Pane::Control(kind)));
        let mut content = column().px_3().pt_1().pb_3();
        if !tiles.is_empty() {
            let at = (context, kind, scope);
            content = content.child(if kind == ControlPane::Actions {
                self.action_buttons(at, &tiles, ready, cx)
            } else {
                self.tiles(at, &tiles, width - 24., ready, cx)
            });
        }
        for (place, shown) in rows.iter().enumerate() {
            let control = ControlRow {
                context,
                index: shown.index,
                command: shown.command,
                value: &shown.value,
                draft: inputs.get(shown.index).cloned().unwrap_or_default(),
                ready,
            };
            let line = self.control_row(control, window, cx);
            content = content.child(line.when(place == 0 && !tiles.is_empty(), |s| s.mt_3()));
        }
        let shows_covenant = kind == ControlPane::Stats
            && context.section == Section::Player
            && context.game == Game::DarkSouls2
            && filter.is_empty();
        if shows_covenant {
            content = content.child(self.covenant_row(context, ready, window, cx));
        } else if is_empty && !filter.is_empty() && self.says_no_matches(context, kind, scope) {
            content = content.child(muted("No matches"));
        }
        if context.game == Game::DarkSouls1 {
            content = self.append_ds1_controls(content, context, (kind, beside), window, cx);
        } else if is_empty && filter.is_empty() && !shows_covenant {
            content = content.child(muted("No controls in this pane."));
        }
        let content = self.measured(context, kind, content);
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
        !self.is_working()
            && (context.game != Game::DarkSouls1 || self.snapshot.ds1_ready)
            && (context.game != Game::DarkSouls1
                || context.section != Section::Target
                || self.snapshot.ds1_settings.target_polling && self.snapshot.target.is_some())
            && (context.section == Section::AttachOptions
                || self.snapshot.connection.is_some() && self.snapshot.game == Some(context.game))
    }

    /// The command line for a control, if it has one.
    pub(super) fn copied_command(
        &self,
        context: FeatureContext,
        command: &Command,
    ) -> Option<String> {
        if context.section == Section::AttachOptions {
            return None;
        }
        let key = command.key().filter(|key| {
            (veyveytool_core::game::commands(context.game).get_command(key)).is_some()
        })?;
        Some(search::cli(
            context.game,
            key,
            veyveytool_core::action::template_value(command),
        ))
    }

    fn control_copy_button(
        &self,
        context: FeatureContext,
        index: usize,
        command: &Command,
        name: &str,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let text = self.copied_command(context, command)?;
        let button = self
            .button(
                format!("copy-{index}"),
                "",
                Action::Go(Destination::Copy(text)),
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
            ..
        } = control;
        let name = command.to_string();
        // On the target's page they are all the target's.
        let name = match name.strip_prefix("Target ") {
            Some(name) if context.section == Section::Target => name.to_owned(),
            _ => name,
        };
        let copy = self.control_copy_button(context, index, command, &name, cx);
        let mut line = div()
            .group("control-row")
            .relative()
            .flex_shrink_0()
            .min_h(dp(36.))
            .py(dp(4.))
            .flex()
            .flex_col()
            .justify_center();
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
            .when(!stat, |s| s.w(dp(168.)).flex_shrink_0())
            .when(stat, |s| {
                s.child(step(self, format!("dec-{index}"), "remove", -1, "Decrease"))
            })
            .child(
                div()
                    .when(stat, |s| s.w(dp(64.)))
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
        (kind, beside): (ControlPane, Beside),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let with_values =
            kind == ControlPane::Values || kind == ControlPane::Actions && !beside.values;
        if context.section == Section::Events && with_values {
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
            if with_values && let Some(position) = self.snapshot.ds1_position {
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

fn control_visible(kind: ControlPane, command: &Command, section: Section, beside: Beside) -> bool {
    match command {
        Command::Toggle(_) => kind == ControlPane::Modifiers,
        Command::Stat(_) => kind == ControlPane::Stats,
        // The buttons of a boss stand with its switches.
        Command::Unit(_) if section == Section::Events && !beside.actions => {
            kind == ControlPane::Modifiers
        }
        Command::Unit(_) => kind == ControlPane::Actions,
        _ if beside.values => kind == ControlPane::Values,
        _ => kind == ControlPane::Actions,
    }
}

/// The controls whose own name or group has the text of `filter`.
fn matching(section: Section, mut shown: Vec<Shown>, filter: &str) -> Vec<Shown> {
    if filter.is_empty() {
        return shown;
    }
    let all = shown.iter().map(|shown| (shown.index, shown.command));
    let in_group: Vec<usize> = (veyveytool_core::groups::grouped(section, all).into_iter())
        .filter(|(title, _)| title.to_lowercase().contains(filter))
        .flat_map(|(_, placed)| placed.into_iter().map(|control| control.index))
        .collect();
    shown.retain(|shown| {
        let tile = matches!(shown.command, Command::Toggle(_) | Command::Unit(_));
        shown.command.to_string().to_lowercase().contains(filter)
            || tile && in_group.contains(&shown.index)
    });
    shown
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
    use super::{
        Beside, ControlPane, Shown, catalog, control_visible, format_ds1_position, matching,
    };
    use veyveytool_core::{
        domain::Section,
        game::{Command, GAMES, Game},
    };

    #[test]
    fn format_ds1_position_falls_back_to_map_code_for_unknown_block() {
        let block = u32::from_be_bytes([99, 1, 2, 3]);
        assert_eq!(
            format_ds1_position([1.5, -2.25, 3.0], 0.75, block),
            "Position: 1.50, -2.25, 3.00 · Angle 0.75 · m99_01_02_03"
        );
    }

    #[test]
    fn every_control_is_in_one_pane_whatever_is_open_beside_it() {
        use ControlPane::{Actions, Modifiers, Stats, Values};
        let sections = Section::ALL.into_iter();
        for game in GAMES {
            for (section, command) in sections.clone().flat_map(|section| {
                (catalog::controls(game, section).iter()).map(move |command| (section, command))
            }) {
                for (values, actions) in [(true, true), (true, false), (false, true)] {
                    let beside = Beside { values, actions };
                    let mut panes = vec![Modifiers, Stats];
                    panes.extend(values.then_some(Values));
                    panes.extend(actions.then_some(Actions));
                    let shown = (panes.iter())
                        .filter(|pane| control_visible(**pane, command, section, beside));
                    let needs_actions = !actions
                        && section != Section::Events
                        && matches!(command, Command::Unit(_));
                    assert_eq!(
                        shown.count(),
                        usize::from(!needs_actions),
                        "{game}: {command}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_filter_finds_controls_by_name_and_by_group() {
        let shown = |filter: &str| -> Vec<String> {
            let controls = catalog::controls(Game::EldenRing, Section::Events).iter();
            let shown = (controls.enumerate())
                .map(|(index, command)| Shown {
                    index,
                    command,
                    value: String::new(),
                })
                .collect();
            (matching(Section::Events, shown, filter).iter())
                .map(|shown| shown.command.to_string())
                .collect()
        };
        assert_eq!(shown("rykard"), ["Rykard: No Mega Attack"]);
        assert_eq!(shown("erdtree"), ["DLC Clear"]);
        assert_eq!(shown("dancing lion").len(), 8);
        assert!(shown("nothing like it").is_empty());
    }
}
