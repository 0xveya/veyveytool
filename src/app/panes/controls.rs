//! The commands of a feature: switches, values and buttons.
use super::*;
use std::sync::Arc;
use veyveytool_core::{
    controls::{self, Beside, Group, Placed},
    looks::Look,
};

/// A control with its value in the game.
pub(super) struct Shown<'a> {
    pub(super) placed: &'a Placed,
    /// The page it's from.
    pub(super) context: FeatureContext,
    pub(super) value: String,
    pub(super) ready: bool,
}

impl Shown<'_> {
    pub(super) fn command(&self) -> &'static Command {
        self.placed.known.command
    }

    pub(super) fn is_switch(&self) -> bool {
        self.placed.known.is_switch()
    }

    pub(super) fn is_number(&self) -> bool {
        self.placed.known.is_number()
    }

    pub(super) fn is_on(&self) -> bool {
        self.is_switch() && self.value == "On"
    }

    pub(super) fn name(&self) -> SharedString {
        self.placed.name.clone().into()
    }

    /// The color somebody chose for it.
    pub(super) fn color(&self) -> Option<u32> {
        self.placed.own.color.map(color_of)
    }

    /// How it's drawn on a page with this look.
    pub(super) fn look(&self, page: &Look) -> Look {
        let own = &self.placed.own;
        Look {
            switch: own.switch.unwrap_or(page.switch),
            number: own.number.unwrap_or(page.number),
            press: own.press.unwrap_or(page.press),
            ..*page
        }
    }
}

pub(super) enum ShownItem<'a> {
    Control(Shown<'a>),
    Heading(&'a Arc<str>),
    Space,
}

/// A group of a pane with what's shown of it.
pub(super) struct ShownGroup<'a> {
    pub(super) group: &'a Group,
    /// With their places in the group.
    pub(super) items: Vec<(usize, ShownItem<'a>)>,
}

impl ShownGroup<'_> {
    pub(super) fn key(&self) -> SharedString {
        self.group.key.clone().into()
    }

    pub(super) fn controls(&self) -> impl Iterator<Item = &Shown<'_>> {
        self.items.iter().filter_map(|(_, item)| match item {
            ShownItem::Control(shown) => Some(shown),
            _ => None,
        })
    }

    pub(super) fn has_numbers(&self) -> bool {
        self.controls().any(Shown::is_number)
    }

    /// How many of its switches are on.
    pub(super) fn on(&self) -> usize {
        self.controls().filter(|shown| shown.is_on()).count()
    }

    /// Its title, or what to call it if that's needed and it has none.
    pub(super) fn title(&self, is_needed: bool) -> SharedString {
        if is_needed {
            super::arrange::group_label(self.group)
        } else {
            self.group.title.clone().into()
        }
    }
}

impl Desktop {
    pub(super) fn panes_beside(&mut self, context: FeatureContext, scope: Scope) -> Beside {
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
        let beside = self.panes_beside(context, scope);
        let groups = self.page_groups(context, beside, true);
        let feature = self.workspace.ensure(context);
        let panes = feature.layout.as_ref().map(Layout::values);
        let first = panes.is_none_or(|panes| {
            !panes.contains(&Pane::Control(kind)) || panes.first() == Some(&Pane::Control(kind))
        });
        let filter = feature.filter.trim().to_lowercase();
        first
            && !(groups.iter())
                .any(|group| group.items.iter().any(|item| finds(group, item, &filter)))
    }

    /// The groups of a pane with the values of their controls. A search also
    /// finds groups that are hidden.
    fn shown_groups<'a>(
        &self,
        context: FeatureContext,
        kind: ControlPane,
        groups: &'a [Group],
        filter: &str,
    ) -> Vec<ShownGroup<'a>> {
        let page = self.panes.pages.get(context);
        let is_searched = !filter.is_empty();
        let is_hidden = |group: &Group| page.is_some_and(|page| page.is_hidden(&group.key));
        let control = |placed: &'a Placed| {
            let from = FeatureContext {
                section: placed.known.section,
                ..context
            };
            let value = (self.snapshot.values.iter())
                .find(|(section, _)| *section == from.section)
                .and_then(|(_, values)| values.get(placed.known.index)?.clone());
            Shown {
                placed,
                context: from,
                value: value.unwrap_or_default(),
                ready: self.controls_ready(from),
            }
        };
        (groups.iter())
            .filter(|group| group.pane == kind && (is_searched || !is_hidden(group)))
            .map(|group| {
                let items = (group.items.iter().enumerate())
                    .filter(|(_, item)| !is_searched || finds(group, item, filter))
                    .map(|(at, item)| {
                        let item = match item {
                            controls::Shown::Control(placed) => ShownItem::Control(control(placed)),
                            controls::Shown::Heading(text) => ShownItem::Heading(text),
                            controls::Shown::Space => ShownItem::Space,
                        };
                        (at, item)
                    });
                ShownGroup {
                    items: items.collect(),
                    group,
                }
            })
            .collect()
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
        let filter = self.workspace.ensure(context).filter.trim().to_lowercase();
        let ready = self.controls_ready(context);
        let arranging = self.is_arranging(scope, context, Pane::Control(kind));
        let groups = self.page_groups(context, beside, !filter.is_empty());
        let mut shown = self.shown_groups(context, kind, &groups, &filter);
        if !arranging {
            // Only while a page is edited there is something to do with them.
            shown.retain(|shown| !shown.items.is_empty());
        }
        let is_empty = shown.is_empty();
        let width = self.pane_width(scope, Slot::pane(context, Pane::Control(kind)));
        let look = self.look_of(context);
        let at = (context, kind, scope);
        let mut content = (column().px_3().pt_1().pb_3())
            .children(self.groups_view(at, &look, &shown, width - 24., window, cx))
            .children(arranging.then(|| self.new_group_button(kind, cx)));
        let shows_covenant = kind == ControlPane::Stats
            && context.section == Section::Player
            && context.game == Game::DarkSouls2
            && filter.is_empty();
        if shows_covenant {
            content = content.child(self.covenant_row(&look, context, ready, window, cx));
        } else if is_empty && !filter.is_empty() && self.says_no_matches(context, kind, scope) {
            content = content.child(muted("No matches"));
        }
        if context.game == Game::DarkSouls1 {
            content = self.append_ds1_controls(content, context, (kind, beside), window, cx);
        } else if is_empty && filter.is_empty() && !shows_covenant && !arranging {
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

    pub(super) fn control_copy_button(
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
                format!("copy-{:?}-{index}", context.section),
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

    fn covenant_row(
        &mut self,
        look: &Look,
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

        let selected = self.snapshot.covenant.map(usize::from);
        let target = (context, Selection::Covenant);
        let about = ("Choose covenant", ready);
        let choice = self.choice(look, target, (choices, selected), about, window, cx);
        let wide = (look.columns > 0).then(|| f32::from(look.width));
        column()
            .gap_2()
            .py_2()
            .when_some(wide, |s, wide| s.max_w(dp(wide)))
            .child(label("Covenant").text_size(dp(f32::from(look.text))))
            .child(choice)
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
            let look = self.look_of(context);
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
                        .child(self.press(
                            &look,
                            "event-read",
                            "Read flag",
                            Action::EventRead(context),
                            ready,
                            cx,
                        ))
                        .child(self.press(
                            &look,
                            "event-set",
                            "Set ON",
                            Action::EventWrite(context, true),
                            ready,
                            cx,
                        ))
                        .child(self.press(
                            &look,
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

/// Whether a search for `filter` finds something of a group: by its own name,
/// or a switch or button by the title of its group.
fn finds(group: &Group, item: &controls::Shown, filter: &str) -> bool {
    let controls::Shown::Control(placed) = item else {
        return false;
    };
    let has = |text: &str| text.to_lowercase().contains(filter);
    has(&placed.known.command.to_string())
        || has(&placed.name)
        || !placed.known.is_number() && has(&group.title)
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
    use super::{Beside, FeatureContext, controls, finds, format_ds1_position};
    use veyveytool_core::{arrangement::Arrangement, domain::Section, game::Game};

    #[test]
    fn format_ds1_position_falls_back_to_map_code_for_unknown_block() {
        let block = u32::from_be_bytes([99, 1, 2, 3]);
        assert_eq!(
            format_ds1_position([1.5, -2.25, 3.0], 0.75, block),
            "Position: 1.50, -2.25, 3.00 · Angle 0.75 · m99_01_02_03"
        );
    }

    #[test]
    fn a_filter_finds_controls_by_name_and_by_group() {
        let context = FeatureContext {
            game: Game::EldenRing,
            section: Section::Events,
        };
        let beside = Beside {
            values: true,
            actions: false,
        };
        let groups = controls::groups(context, &Arrangement::default(), beside);
        let shown = |filter: &str| -> Vec<String> {
            (groups.iter())
                .flat_map(|group| group.items.iter().map(move |item| (group, item)))
                .filter(|(group, item)| finds(group, item, filter))
                .filter_map(|(_, item)| match item {
                    controls::Shown::Control(placed) => Some(placed.known.command.to_string()),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(shown("rykard"), ["Rykard: No Mega Attack"]);
        assert_eq!(shown("erdtree"), ["DLC Clear"]);
        assert_eq!(shown("dancing lion").len(), 8);
        assert!(shown("nothing like it").is_empty());
    }
}
