//! Switches and one-shot actions as tiles, in named groups.
use super::*;
use super::{
    arrange::{GroupKey, group_label},
    controls::Shown,
    numbers,
    pieces::{self, Piece},
};
use gpui::component::menu::ContextMenuExt as _;
use veyveytool_core::{
    groups::{self, Placed},
    looks::{Around, Look, Press},
};

/// Events have longer names than other pages, by so much.
const LONGER: f32 = 16.;
/// Between groups, on top of what is between controls.
const GROUP_GAP: (f32, f32) = (16., 12.);
const CARD_PADDING: f32 = 12.;
/// Where a group is shown.
type At = (FeatureContext, ControlPane, Scope);
/// More than this many groups never share a line.
const PER_LINE: usize = 3;
/// As many controls as fit beside each other are never more than this.
const MOST_COLUMNS: usize = 6;
/// Narrower than this, names are cut off.
const READABLE: f32 = 130.;

/// What a tile is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum Tile {
    /// Lights up while it's on.
    Switch(bool),
    Button,
}

/// What is around the groups of a page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Frame {
    pub(super) is_card: bool,
    pub(super) is_outlined: bool,
    pub(super) padding: f32,
}

impl Frame {
    /// `inset` is what controls keep from their edge themselves.
    fn new(look: &Look, section: Section, inset: f32) -> Self {
        let is_card = match look.around {
            // What a boss has is one thing among many.
            Around::Auto => section == Section::Events,
            around => around == Around::Card,
        };
        let is_outlined = look.around == Around::Outline;
        Self {
            is_card,
            is_outlined,
            padding: CARD_PADDING - inset,
        }
    }

    fn is_there(self) -> bool {
        self.is_card || self.is_outlined
    }
}

/// How wide a control is when `columns` of them share a line with the gaps
/// between them and between the groups of the line.
struct Grid {
    columns: usize,
    tile: f32,
    gap: f32,
}

impl Grid {
    /// `padding` is what the frame of a group takes on either side.
    fn new(look: &Look, width: f32, section: Section, padding: Option<f32>) -> Self {
        let gap = f32::from(look.space);
        let longer = if section == Section::Events {
            LONGER
        } else {
            0.
        };
        let least = f32::from(look.width) + longer;
        let fixed = usize::from(look.columns);
        let is_fixed = fixed > 0;
        let columns = if is_fixed {
            // As many as were asked for, if there's room for their names.
            let fit = ((width + gap) / (READABLE + gap)).floor().max(1.) as usize;
            fixed.min(fit)
        } else {
            let columns = ((width + gap) / (least + gap)).floor().max(1.) as usize;
            columns.min(MOST_COLUMNS)
        };
        // With fixed columns, every group has its own lines.
        let groups = if is_fixed { 1 } else { PER_LINE.min(columns) } as f32;
        let padding = padding.unwrap_or(0.) * 2. * groups;
        let gaps = gap * (columns as f32 - 1.) + GROUP_GAP.0 * (groups - 1.);
        let tile = (width - gaps - padding - 2. * groups) / columns as f32;
        let (least, most) = if is_fixed {
            (24., f32::from(look.width))
        } else {
            (f32::from(look.width) * 0.6, f32::INFINITY)
        };
        Self {
            columns,
            tile: tile.min(most).max(least),
            gap,
        }
    }

    /// The width of `count` controls beside each other.
    fn width(&self, count: usize) -> f32 {
        let count = count.clamp(1, self.columns) as f32;
        count * self.tile + (count - 1.) * self.gap
    }
}

/// What a tile does when clicked, if that can't be taken back.
fn is_harmful(name: &str) -> bool {
    matches!(name, "Die" | "Kill" | "Kill Others")
}

impl Desktop {
    /// How wide the inside of a pane was when it was last drawn.
    pub(super) fn pane_width(&self, scope: Scope, slot: Slot) -> f32 {
        (self.ui.bounds.get(&scope.slot_key(slot)))
            .map(|bounds| scale::units(bounds.get().size.width))
            .filter(|width| *width > 1.)
            .unwrap_or(900.)
    }

    /// Switches and buttons in their groups.
    pub(super) fn groups_view(
        &self,
        (context, pane, scope): At,
        look: &Look,
        shown: &[Shown],
        width: f32,
        ready: bool,
        cx: &Context<Self>,
    ) -> Div {
        let arranging = self.is_arranging(scope, context, Pane::Control(pane));
        // Buttons on their own are as wide as their names, even as tiles.
        let are_actions = pane == ControlPane::Actions;
        let frame = |inset| Frame::new(look, context.section, inset);
        let is_boxed = frame(0.).is_there();
        // Buttons with nothing around them begin at the edge.
        let inset = if pieces::is_bare(look) && (!are_actions || is_boxed) {
            pieces::INSET
        } else {
            0.
        };
        let frame = frame(inset);
        // The names of bare controls begin where the title of the pane does.
        let outdent = if frame.is_there() { 0. } else { inset };
        let width = width + outdent * 2.;
        let is_spaced = frame.is_there() || arranging;
        let padding = is_spaced.then_some(frame.padding);
        let grid = Grid::new(look, width, context.section, padding);
        let is_fixed = look.columns > 0;
        let is_cell = |is_switch: bool| {
            pieces::is_cell(look, is_switch)
                && (is_switch || !are_actions || look.press == Press::Row)
        };
        let groups = grouped(context, shown);
        let names: Rc<[_]> = groups.iter().map(|(title, _)| *title).collect();
        let groups = self.arranged(context, groups);
        let has_titles = look.titles && groups.iter().any(|(title, _)| !title.is_empty());
        let space = f32::from(look.space);
        let (gap_x, gap_y) = if is_spaced {
            let gap = (space * 1.5).max(8.);
            (
                gap,
                if are_actions && arranging {
                    CARD_PADDING
                } else {
                    gap
                },
            )
        } else if are_actions {
            (GROUP_GAP.0 + space, CARD_PADDING)
        } else {
            (GROUP_GAP.0 + space, GROUP_GAP.1 + space)
        };
        let views = groups.into_iter().map(|(title, placed)| {
            let is_switch = |index| {
                (shown.iter().find(|shown| shown.index == index))
                    .is_some_and(|shown| matches!(shown.command, Command::Toggle(_)))
            };
            let on = (placed.iter())
                .filter(|control| is_on(shown, control.index))
                .count();
            let cells = (placed.iter())
                .filter(|control| is_cell(is_switch(control.index)))
                .count();
            // Beside buttons that are as wide as their names, so is the rest,
            // unless there is a column that everything lines up in.
            let has_cells = cells > 0 && (is_fixed || cells == placed.len());
            let content = || {
                let controls = placed.iter().map(|control| {
                    let is_cell = has_cells && is_cell(is_switch(control.index));
                    let view = self.control_piece(context, look, shown, control, ready, cx);
                    let view = view.when(is_cell, |view| view.w(dp(grid.tile)));
                    (is_cell, view)
                });
                let title = if arranging { group_label(title) } else { title };
                let has_title = has_titles && (!is_fixed || !title.is_empty());
                let heading = (arranging || has_title).then(|| {
                    self.group_title(title, on)
                        .when(inset > 0., |s| s.pl(dp(inset)))
                });
                (heading, flow(controls, space, inset))
            };
            let group = GroupKey {
                scope,
                context,
                pane,
                title,
            };
            let is_full = is_fixed && frame.is_there();
            let room = grid.width(if is_full { grid.columns } else { cells });
            let around = if is_spaced { frame.padding * 2. } else { 0. };
            self.group_view(group, &names, frame, content, cx)
                // A little more, as widths are rounded to pixels.
                .when(has_cells || is_full, |s| s.w(dp(room + 2. + around)))
                // Room for the button that hides it.
                .when(!has_cells && arranging, |s| s.min_w(dp(140.)))
        });
        let line = (div().flex().mx(dp(-outdent)))
            .gap_x(dp(gap_x))
            .gap_y(dp(gap_y));
        let line = if is_fixed {
            line.flex_col()
        } else {
            line.flex_wrap()
        };
        line.items_start().children(views)
    }

    /// A button that looks like a tile, as wide as what it's in.
    pub(in crate::app) fn tile_button(
        &self,
        id: impl Into<SharedString>,
        name: impl Into<SharedString>,
        look: Tile,
        action: Action,
        ready: bool,
        cx: &Context<Self>,
    ) -> Button {
        let name = name.into();
        let piece = Piece {
            id: id.into(),
            on: match look {
                Tile::Switch(on) => Some(on),
                Tile::Button => None,
            },
            ready,
            is_harmful: is_harmful(&name),
            keys: None,
            name,
        };
        (piece.button(&Look::default(), cx)).on_click(
            cx.listener(move |this, _, window, cx| this.action(action.clone(), window, cx)),
        )
    }

    pub(in crate::app) fn group_title(&self, title: &'static str, on: usize) -> Div {
        row()
            .h(dp(18.))
            .gap_2()
            .child(
                label(title)
                    .text_size(dp(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(TEXT.rgb())
                    .truncate(),
            )
            .when(on > 0, |s| {
                s.child(
                    label(format!("{on} on"))
                        .text_size(dp(12.))
                        .flex_shrink_0()
                        .text_color(ACCENT.rgb()),
                )
            })
    }

    /// A switch or a button of the game with everything it has: the click, its
    /// menu and the mark that shows where a search went.
    fn control_piece(
        &self,
        context: FeatureContext,
        look: &Look,
        shown: &[Shown],
        Placed { index, name }: &Placed,
        ready: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let index = *index;
        let command = shown.iter().find(|shown| shown.index == index);
        let is_switch = command.is_some_and(|shown| matches!(shown.command, Command::Toggle(_)));
        let full = command.map_or_else(|| name.clone(), |shown| shown.command.to_string());
        let keys = command
            .filter(|_| look.hotkeys)
            .and_then(|shown| self.hotkey_of(context, shown.command));
        let piece = Piece {
            id: format!("control-{index}").into(),
            name: name.clone().into(),
            on: is_switch.then(|| is_on(shown, index)),
            ready,
            is_harmful: is_harmful(name),
            keys,
        };
        let action = Action::Control(context, index, false);
        let button = piece.button(look, cx).accessibility_label(full).on_click(
            cx.listener(move |this, _, window, cx| this.action(action.clone(), window, cx)),
        );
        let copy = command.and_then(|shown| self.copied_command(context, shown.command));
        let desktop = cx.entity();
        div()
            .id(SharedString::from(format!("tile-{index}")))
            .relative()
            .flex_shrink_0()
            .child(button)
            .children(self.landing_color(context, Some(index)).map(|color| {
                div()
                    .absolute()
                    .inset_0()
                    .border_2()
                    .rounded(dp(f32::from(look.radius)))
                    .border_color(color)
            }))
            .map(|tile| match copy {
                Some(text) => div()
                    .id(SharedString::from(format!("tile-menu-{index}")))
                    .flex_shrink_0()
                    .child(tile.w_full().context_menu(move |menu, _, _| {
                        menu.item(Self::menu_action(
                            &desktop,
                            "Copy CLI command",
                            Action::Go(Destination::Copy(text.clone())),
                        ))
                    })),
                None => tile,
            })
    }

    /// The hotkey that runs a command in its game.
    pub(super) fn hotkey_of(
        &self,
        context: FeatureContext,
        command: &Command,
    ) -> Option<SharedString> {
        let key = command.key()?;
        let entries = &self.hotkeys.config.entries;
        let hotkey = (entries.iter()).find(|entry| entry.runs(context.game, key))?;
        let keys = [&hotkey.combo, &hotkey.pad];
        let keys = keys.into_iter().find(|keys| !keys.trim().is_empty())?;
        Some(keys.trim().to_owned().into())
    }
}

/// Switches of the group that shows how a look looks.
const SAMPLE: [(&str, &[&str]); 2] = [
    ("Survive", &["No Death", "No Damage", "Infinite Poise"]),
    ("Infinite", &["Stamina", "FP"]),
];

/// Which of them are on.
#[derive(Clone, Copy, Debug)]
pub(in crate::app) struct Sample([bool; 5]);

impl Default for Sample {
    fn default() -> Self {
        Self([true, false, false, true, false])
    }
}

impl Sample {
    pub(in crate::app) fn toggle(&mut self, index: usize) {
        if let Some(on) = self.0.get_mut(index) {
            *on = !*on;
        }
    }
}

impl Desktop {
    /// Some controls as they are with a look, in a pane this wide. `click` is
    /// what clicking a switch does, if they aren't only to look at.
    pub(in crate::app) fn sample_view(
        &self,
        look: &Look,
        width: f32,
        sample: Sample,
        click: Option<fn(usize) -> Action>,
        cx: &Context<Self>,
    ) -> Div {
        let is_bare = pieces::is_bare(look);
        let inset = if is_bare { pieces::INSET } else { 0. };
        let frame = Frame::new(look, Section::Player, inset);
        let padding = frame.is_there().then_some(frame.padding);
        let outdent = if frame.is_there() { 0. } else { inset };
        let room = width;
        let width = width + outdent * 2.;
        let grid = Grid::new(look, width, Section::Player, padding);
        let space = f32::from(look.space);
        let is_cell = pieces::is_cell(look, true);
        let mut index = 0;
        // A small picture has room for one of them.
        let count = if click.is_some() { SAMPLE.len() } else { 1 };
        let groups: Vec<_> = (SAMPLE.iter().take(count))
            .map(|&(title, names)| {
                let on = &sample.0[index..index + names.len()];
                let count = on.iter().filter(|on| **on).count();
                let switches = names.iter().map(|&name| {
                    let at = index;
                    index += 1;
                    let piece = Piece {
                        id: format!("sample-{at}").into(),
                        name: name.into(),
                        on: Some(sample.0[at]),
                        ready: true,
                        is_harmful: false,
                        keys: (look.hotkeys && at == 0).then(|| "F1".into()),
                    };
                    let button = piece.button(look, cx);
                    let button = match click {
                        Some(click) => button.on_click(cx.listener(move |this, _, window, cx| {
                            this.action(click(at), window, cx)
                        })),
                        None => button.tab_stop(false),
                    };
                    let view = div()
                        .id(SharedString::from(format!("sample-at-{at}")))
                        .flex_shrink_0()
                        .when(is_cell, |view| view.w(dp(grid.tile)))
                        .child(button);
                    (is_cell, view)
                });
                let switches = flow(switches, space, inset);
                let around = if frame.is_there() {
                    frame.padding * 2.
                } else {
                    0.
                };
                column()
                    .flex_shrink_0()
                    .max_w_full()
                    .gap_2()
                    .rounded_lg()
                    .when(is_cell, |group| {
                        group.w(dp(grid.width(names.len()) + 2. + around))
                    })
                    .when(frame.is_there(), |group| {
                        group.py(dp(12.)).px(dp(frame.padding))
                    })
                    .when(frame.is_card, |group| group.bg(TILE.rgb()))
                    .when(frame.is_outlined, |group| {
                        group.border_1().border_color(BORDER.rgb())
                    })
                    .when(look.titles, |group| {
                        group.child(self.group_title(title, count).pl(dp(inset)))
                    })
                    .child(switches)
            })
            .collect();
        let groups = div()
            .flex()
            .mx(dp(-outdent))
            .gap_x(dp(GROUP_GAP.0 + space))
            .gap_y(dp(GROUP_GAP.1 + space))
            .map(|line| match look.columns {
                0 => line.flex_wrap(),
                _ => line.flex_col(),
            })
            .items_start()
            .children(groups);
        let is_own_line = look.press == Press::Row;
        let actions = ["Quitout", "Die"].map(|name| {
            let piece = Piece {
                id: name.into(),
                name: name.into(),
                on: None,
                ready: true,
                is_harmful: is_harmful(name),
                keys: None,
            };
            div()
                .when(is_own_line, |line| line.w(dp(grid.tile)))
                .child(piece.button(look, cx).tab_stop(false))
        });
        let actions = div()
            .flex()
            .flex_wrap()
            .gap(dp(space.max(4.)))
            .children(actions);
        let (columns, wide) = numbers::lines(look, room);
        let number = |name, value, share, is_stat| {
            numbers::drawn(look, name, value, share, is_stat, wide, cx).w(dp(wide))
        };
        let numbers = div()
            .flex()
            .gap_x_6()
            .map(|line| match columns {
                1 => line.flex_col(),
                _ => line.flex_wrap(),
            })
            .child(number("Vigor", "40", 0.4, true))
            .when(click.is_some(), |line| {
                line.child(number("Game Speed", "1", 0.33, false))
            });
        column()
            .gap(dp(GROUP_GAP.1 + space))
            .child(groups)
            .child(actions)
            .child(numbers)
    }
}

/// Controls one after the other: those that are all of one width in columns,
/// and the others beside each other. `space` is between them, and `inset` what
/// those in columns keep from their edge.
fn flow(controls: impl Iterator<Item = (bool, Stateful<Div>)>, space: f32, inset: f32) -> Div {
    let mut runs: Vec<(bool, Vec<Stateful<Div>>)> = Vec::new();
    for (is_cell, view) in controls {
        match runs.last_mut() {
            Some((kind, run)) if *kind == is_cell => run.push(view),
            _ => runs.push((is_cell, vec![view])),
        }
    }
    let line = |(is_cell, run): (bool, Vec<Stateful<Div>>)| {
        // Without toggles that line up, there has to be something in between.
        let gap = if is_cell { space } else { space.max(4.) };
        let inset = if is_cell { 0. } else { inset };
        (div().flex().flex_wrap().px(dp(inset)).gap(dp(gap))).children(run)
    };
    if runs.len() == 1 {
        return line(runs.remove(0));
    }
    column()
        .gap(dp(space.max(4.)))
        .children(runs.into_iter().map(line))
}

fn grouped(context: FeatureContext, shown: &[Shown]) -> Vec<(&'static str, Vec<Placed>)> {
    groups::grouped(
        context.section,
        shown.iter().map(|shown| (shown.index, shown.command)),
    )
}

fn is_on(shown: &[Shown], index: usize) -> bool {
    shown
        .iter()
        .any(|shown| shown.index == index && shown.value == "On")
}

#[cfg(test)]
mod tests {
    use super::{CARD_PADDING, GROUP_GAP, Grid, Look, PER_LINE, Section};
    use veyveytool_core::looks::GIVEN;

    fn cards(width: f32, section: Section) -> Grid {
        let padding = (section == Section::Events).then_some(CARD_PADDING);
        Grid::new(&Look::default(), width, section, padding)
    }

    #[test]
    fn a_full_line_of_groups_fits_at_any_width() {
        for width in (120..2400).step_by(7).map(|width| width as f32) {
            for (name, look) in GIVEN {
                for padding in [None, Some(CARD_PADDING)] {
                    let grid = Grid::new(&look, width, Section::Player, padding);
                    let groups = if look.columns > 0 { 1 } else { PER_LINE };
                    let groups = groups.min(grid.columns);
                    let line = grid.width(grid.columns)
                        + GROUP_GAP.0 * (groups - 1) as f32
                        + (padding.unwrap_or(0.) + 1.) * 2. * groups as f32;
                    assert!(
                        width < 200. || line <= width + 0.1,
                        "{name}, {width}: {line}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_narrow_pane_has_one_tile_below_the_other() {
        assert_eq!(cards(240., Section::Player).columns, 1);
        assert_eq!(cards(340., Section::Player).columns, 2);
        assert_eq!(cards(940., Section::Player).columns, 5);
        assert_eq!(cards(3000., Section::Player).columns, 6);
        assert_eq!(cards(900., Section::Events).columns, 4);
    }

    #[test]
    fn fixed_columns_stay_calm_in_a_wide_window() {
        let look = Look {
            columns: 1,
            width: 420,
            ..Look::default()
        };
        let tile = |width| Grid::new(&look, width, Section::Player, None).tile;
        assert_eq!(tile(1800.), 420.);
        assert_eq!(tile(302.), 300.);
        let two = Look { columns: 2, ..look };
        assert_eq!(Grid::new(&two, 300., Section::Player, None).columns, 2);
        assert_eq!(Grid::new(&two, 220., Section::Player, None).columns, 1);
    }
}
