//! Switches and one-shot actions as tiles, in named groups.
use super::*;
use super::{
    arrange::{GroupKey, group_label},
    controls::Shown,
};
use gpui::component::menu::ContextMenuExt as _;
use veyveytool_core::groups::{self, Placed};

/// Tiles are this wide at least; a narrower pane has one below the other.
const TILE_WIDTH: f32 = 164.;
/// Events have longer names.
const CARD_TILE_WIDTH: f32 = 180.;
const TILE_HEIGHT: f32 = 40.;
pub(in crate::app) const TILE: u32 = 0x17171b;
const BUTTON: u32 = 0x2a2930;
const GROUP_TITLE: u32 = 0xd8d4de;
const GAP: f32 = 8.;
const GROUP_GAP: f32 = 24.;
const CARD_PADDING: f32 = 12.;
/// Where a group is shown.
type At = (FeatureContext, ControlPane, Scope);
/// More than this many groups never share a line.
const PER_LINE: usize = 3;

/// What a tile is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum Tile {
    /// Lights up while it's on.
    Switch(bool),
    Button,
}

/// How wide a tile is when `columns` of them share `width` with the gaps
/// between tiles and between the groups of a line.
struct Grid {
    columns: usize,
    tile: f32,
}

impl Grid {
    fn new(width: f32, cards: bool) -> Self {
        let least = if cards { CARD_TILE_WIDTH } else { TILE_WIDTH };
        let columns = ((width + GAP) / (least + GAP)).floor().max(1.) as usize;
        let columns = columns.min(6);
        let groups = PER_LINE.min(columns) as f32;
        let gaps = GAP * (columns as f32 - 1.) + (GROUP_GAP - GAP) * (groups - 1.);
        let padding = if cards {
            CARD_PADDING * 2. * groups
        } else {
            0.
        };
        Self {
            columns,
            tile: ((width - gaps - padding - 2. * groups) / columns as f32).max(TILE_WIDTH * 0.6),
        }
    }

    /// The width of `count` tiles beside each other.
    fn width(&self, count: usize) -> f32 {
        let count = count.clamp(1, self.columns) as f32;
        count * self.tile + (count - 1.) * GAP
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

    /// Groups of switches with the buttons that belong to them.
    pub(super) fn tiles(
        &self,
        (context, pane, scope): At,
        shown: &[Shown],
        width: f32,
        ready: bool,
        cx: &Context<Self>,
    ) -> Div {
        let cards = context.section == Section::Events;
        let spaced = cards || self.is_arranging(scope, context, Pane::Control(pane));
        let grid = Grid::new(width, spaced);
        let groups = grouped(context, shown);
        let names: Rc<[_]> = groups.iter().map(|(title, _)| *title).collect();
        div()
            .flex()
            .flex_wrap()
            .items_start()
            .gap_x(dp(if spaced { GAP * 1.5 } else { GROUP_GAP }))
            .gap_y(dp(if spaced { GAP * 1.5 } else { 20. }))
            .children(
                (self.arranged(context, groups).into_iter()).map(|(title, placed)| {
                    let on = (placed.iter())
                        .filter(|control| is_on(shown, control.index))
                        .count();
                    let room = grid.width(placed.len());
                    let content = || {
                        let tiles = placed.iter().map(|control| {
                            self.tile(context, shown, control, ready, cx)
                                .w(dp(grid.tile))
                        });
                        let tiles = div().flex().flex_wrap().gap(dp(GAP)).children(tiles);
                        (Some(self.group_title(title, on)), tiles)
                    };
                    let group = GroupKey {
                        scope,
                        context,
                        pane,
                        title,
                    };
                    self.group_view(group, &names, cards, content, cx)
                        // A little more, as widths are rounded to pixels.
                        .w(dp(room + 2. + if spaced { CARD_PADDING * 2. } else { 0. }))
                }),
            )
    }

    /// One-shot actions, each as wide as its name.
    pub(super) fn action_buttons(
        &self,
        (context, pane, scope): At,
        shown: &[Shown],
        ready: bool,
        cx: &Context<Self>,
    ) -> Div {
        let groups = grouped(context, shown);
        let names: Rc<[_]> = groups.iter().map(|(title, _)| *title).collect();
        let groups = self.arranged(context, groups);
        let arranging = self.is_arranging(scope, context, Pane::Control(pane));
        let titled = arranging || groups.iter().any(|(title, _)| !title.is_empty());
        div()
            .flex()
            .flex_wrap()
            .gap_x(dp(if arranging { GAP * 1.5 } else { GROUP_GAP }))
            .gap_y_3()
            .children(groups.into_iter().map(|(title, placed)| {
                let content = || {
                    let buttons = (placed.iter())
                        .map(|control| self.tile(context, shown, control, ready, cx));
                    let buttons = div().flex().flex_wrap().gap(dp(GAP)).children(buttons);
                    let title = if arranging { group_label(title) } else { title };
                    (titled.then(|| self.group_title(title, 0)), buttons)
                };
                let group = GroupKey {
                    scope,
                    context,
                    pane,
                    title,
                };
                self.group_view(group, &names, false, content, cx)
                    // Room for the button that hides it.
                    .when(arranging, |s| s.min_w(dp(140.)))
            }))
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
        let accent = self.ui.appearance.accent();
        let is_switch = matches!(look, Tile::Switch(_));
        let on = look == Tile::Switch(true);
        let color = if !ready {
            MUTED
        } else if is_harmful(&name) {
            0xfca5a5
        } else {
            TEXT
        };
        let content = row()
            .w_full()
            .gap_2()
            .px_1()
            .text_color(rgb(color))
            .when(!is_switch, |s| s.justify_center())
            .when(on, |s| s.font_weight(FontWeight::MEDIUM))
            .child(label(name.clone()).truncate())
            .when(is_switch, |s| s.child(div().flex_1()))
            .when(on, |s| {
                s.child(
                    div()
                        .flex_shrink_0()
                        .size(dp(8.))
                        .rounded_full()
                        .bg(rgb(accent)),
                )
            });
        Button::new(id.into())
            .ghost()
            .w_full()
            .h(dp(TILE_HEIGHT))
            .rounded(dp(8.))
            .accessibility_label(name)
            .when(is_switch, |button| button.toggled(on))
            .selected(on)
            .bg(if on {
                rgba((accent << 8) | 0x2b)
            } else {
                rgb(if is_switch { TILE } else { BUTTON })
            })
            .disabled(!ready)
            .child(content)
            .on_click(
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
                    .text_color(rgb(GROUP_TITLE))
                    .truncate(),
            )
            .when(on > 0, |s| {
                s.child(
                    label(format!("{on} on"))
                        .text_size(dp(12.))
                        .flex_shrink_0()
                        .text_color(rgb(self.ui.appearance.accent())),
                )
            })
    }

    fn tile(
        &self,
        context: FeatureContext,
        shown: &[Shown],
        Placed { index, name }: &Placed,
        ready: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (index, name) = (*index, name.clone());
        let command = shown.iter().find(|shown| shown.index == index);
        let switch = command.is_some_and(|shown| matches!(shown.command, Command::Toggle(_)));
        let on = is_on(shown, index);
        let full = command.map_or_else(|| name.clone(), |shown| shown.command.to_string());
        let look = if switch {
            Tile::Switch(on)
        } else {
            Tile::Button
        };
        let button = self
            .tile_button(
                format!("control-{index}"),
                name,
                look,
                Action::Control(context, index, false),
                ready,
                cx,
            )
            .accessibility_label(full);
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
                    .rounded(dp(8.))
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
    use super::{CARD_PADDING, GAP, GROUP_GAP, Grid, PER_LINE};

    #[test]
    fn a_full_line_of_groups_fits_at_any_width() {
        for width in (120..2400).step_by(7).map(|width| width as f32) {
            for cards in [false, true] {
                let grid = Grid::new(width, cards);
                let groups = PER_LINE.min(grid.columns);
                let gaps = GAP * (grid.columns - groups) as f32 + GROUP_GAP * (groups - 1) as f32;
                let padding = if cards { CARD_PADDING * 2. } else { 0. } * groups as f32;
                let line = grid.tile * grid.columns as f32 + gaps + padding + 2. * groups as f32;
                assert!(width < 200. || line <= width + 0.1, "{width}: {line}");
            }
        }
    }

    #[test]
    fn a_narrow_pane_has_one_tile_below_the_other() {
        assert_eq!(Grid::new(240., false).columns, 1);
        assert_eq!(Grid::new(340., false).columns, 2);
        assert_eq!(Grid::new(940., false).columns, 5);
        assert_eq!(Grid::new(3000., false).columns, 6);
        assert_eq!(Grid::new(900., true).columns, 4);
    }
}
