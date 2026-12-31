//! Switches and one-shot actions as tiles, in named groups.
use super::*;
use super::{
    arrange::GroupKey,
    controls::{Shown, ShownGroup, ShownItem},
    numbers,
    pieces::{self, Piece},
};
use gpui::component::menu::ContextMenuExt as _;
use veyveytool_core::looks::{Around, Look, Press};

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
/// How wide a number is beside switches and buttons at most.
const NUMBER: f32 = 420.;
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

    /// The same with nothing drawn around it.
    fn nothing(self) -> Self {
        Self {
            is_card: false,
            is_outlined: false,
            ..self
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
    matches!(name, "Die" | "Kill" | "Kill Others" | "Kill All But Target")
}

/// How something is laid out in its group.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// In a column that others line up in.
    Cell,
    /// As wide as its name.
    Natural,
    Number,
    Heading,
    Space,
}

/// How the groups of a pane are laid out.
struct Page {
    context: FeatureContext,
    look: Look,
    frame: Frame,
    grid: Grid,
    /// How wide everything is together.
    width: f32,
    /// What the names of bare controls keep from their edge.
    inset: f32,
    /// How far everything goes over the edges of the pane's contents, so that
    /// those names begin where the title of the pane does.
    outdent: f32,
    is_arranging: bool,
    are_actions: bool,
    has_titles: bool,
}

/// How what's in a group is laid out.
#[derive(Clone, Copy)]
struct Inside {
    has_cells: bool,
    /// Numbers beside each other, and how wide each is.
    columns: usize,
    wide: f32,
    inset: f32,
    /// It's only drawn, to follow the pointer.
    is_ghost: bool,
}

impl Page {
    /// What is around what's in a group.
    fn padding(&self, is_quiet: bool) -> f32 {
        if (self.frame.is_there() && !is_quiet) || self.is_arranging {
            self.frame.padding * 2.
        } else {
            0.
        }
    }

    fn is_cell(&self, shown: &Shown) -> bool {
        let look = shown.look(&self.look);
        pieces::is_cell(&look, shown.is_switch())
            && (shown.is_switch()
                || !self.are_actions
                || look.press == Press::Row
                || shown.placed.own.span > 1)
    }
}

impl Desktop {
    /// How wide the inside of a pane was when it was last drawn.
    pub(super) fn pane_width(&self, scope: Scope, slot: Slot) -> f32 {
        (self.ui.bounds.get(&scope.slot_key(slot)))
            .map(|bounds| scale::units(bounds.get().size.width))
            .filter(|width| *width > 1.)
            .unwrap_or(900.)
    }

    /// The controls of a pane in their groups. Those of switches and buttons
    /// flow beside each other, and those with numbers have lines of their own.
    pub(super) fn groups_view(
        &mut self,
        (context, pane, scope): At,
        look: &Look,
        groups: &[ShownGroup],
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let is_arranging = self.is_arranging(scope, context, Pane::Control(pane));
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
        let outdent = if frame.is_there() || is_arranging {
            0.
        } else {
            inset
        };
        let wide = width + outdent * 2.;
        let is_spaced = frame.is_there() || is_arranging;
        let padding = is_spaced.then_some(frame.padding);
        let page = Page {
            context,
            look: *look,
            frame,
            grid: Grid::new(look, wide, context.section, padding),
            width: wide,
            inset,
            outdent,
            is_arranging,
            are_actions,
            has_titles: look.titles && groups.iter().any(|shown| !shown.group.title.is_empty()),
        };
        let space = f32::from(look.space);
        let (gap_x, gap_y) = if is_spaced {
            let gap = (space * 1.5).max(8.);
            (
                gap,
                if are_actions && is_arranging {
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
        let names: Rc<[SharedString]> = groups.iter().map(ShownGroup::key).collect();
        let mut blocks: Vec<Div> = Vec::new();
        let mut line: Vec<Stateful<Div>> = Vec::new();
        let is_fixed = look.columns > 0;
        let finish = |line: &mut Vec<Stateful<Div>>, blocks: &mut Vec<Div>| {
            if line.is_empty() {
                return;
            }
            let block = (div().flex().mx(dp(-outdent)))
                .gap_x(dp(gap_x))
                .gap_y(dp(gap_y))
                .map(|line| match is_fixed {
                    true => line.flex_col(),
                    false => line.flex_wrap(),
                })
                .items_start()
                .children(line.drain(..));
            let is_first = blocks.is_empty();
            blocks.push(block.when(!is_first, |block| block.mt(dp(gap_y))));
        };
        for shown in groups {
            let has_numbers = shown.has_numbers();
            let is_quiet = has_numbers && shown.group.title.is_empty();
            let key = GroupKey {
                scope,
                context,
                pane,
                key: shown.key(),
            };
            let view = self.group_of_page(&page, shown, key, &names, window, cx);
            if !is_quiet {
                line.push(view);
                continue;
            }
            finish(&mut line, &mut blocks);
            let is_first = blocks.is_empty();
            let gap = if is_arranging { gap_y } else { 12. };
            blocks.push(div().when(!is_first, |block| block.mt(dp(gap))).child(view));
        }
        finish(&mut line, &mut blocks);
        blocks
    }

    /// One group of a page, as wide as what's in it or as its pane.
    fn group_of_page(
        &mut self,
        page: &Page,
        shown: &ShownGroup,
        key: GroupKey,
        names: &Rc<[SharedString]>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let Page { look, frame, .. } = page;
        let is_fixed = look.columns > 0;
        let has_numbers = shown.has_numbers();
        // Numbers say what they are, without a title or anything around them.
        let is_quiet = has_numbers && shown.group.title.is_empty();
        let around = page.padding(is_quiet);
        // Beside buttons that are as wide as their names, so is the rest,
        // unless there is a column that everything lines up in.
        let controls = || shown.controls();
        let cells: usize = (controls().filter(|shown| page.is_cell(shown)))
            .map(|shown| usize::from(shown.placed.own.span.max(1)))
            .sum();
        let has_cells = cells > 0
            && (is_fixed || controls().all(|shown| shown.is_number() || page.is_cell(shown)));
        let is_full = is_fixed && (frame.is_there() && !is_quiet || page.is_arranging);
        let (outdent, inset) = if is_quiet && !page.is_arranging {
            (page.outdent, 0.)
        } else {
            (0., page.inset)
        };
        let most = page.width - outdent * 2.;
        let room = most - around - inset * 2.;
        let (columns, wide) = numbers::lines(look, room);
        // Beside switches, numbers don't go across the whole page.
        let wide = if is_quiet { wide } else { wide.min(NUMBER) };
        let width = if has_numbers {
            let count = controls().filter(|shown| shown.is_number()).count();
            let line = numbers::spanned(wide, columns, count.min(columns) as u8) + inset * 2.;
            let cells = match () {
                () if is_full => page.grid.width(page.grid.columns),
                () if has_cells => page.grid.width(cells),
                () => 0.,
            };
            (is_fixed || !is_quiet).then(|| line.max(cells))
        } else if has_cells || is_full {
            let count = if is_full { page.grid.columns } else { cells };
            Some(page.grid.width(count))
        } else {
            None
        };
        // A little more, as widths are rounded to pixels.
        let width = width.map(|width| (width + 2. + around).min(most));
        let is_dragged = (self.panes.group.as_ref())
            .is_some_and(|drag| drag.is_active() && *drag.group() == key);
        let inside = Inside {
            has_cells,
            columns,
            wide,
            inset,
            is_ghost: false,
        };
        let ghost = is_dragged.then(|| {
            let inside = Inside {
                is_ghost: true,
                ..inside
            };
            self.group_content(page, shown, inside, window, cx)
        });
        let content = self.group_content(page, shown, inside, window, cx);
        let frame = if is_quiet { frame.nothing() } else { *frame };
        self.group_view(key, shown, names, frame, (content, ghost), cx)
            .when_some(width, |s, width| s.w(dp(width)))
            .when(has_numbers && width.is_none(), |s| s.w_full())
            // Room for the button that hides it.
            .when(width.is_none() && page.is_arranging, |s| s.min_w(dp(140.)))
    }

    /// The title of a group and what's in it.
    fn group_content(
        &mut self,
        page: &Page,
        shown: &ShownGroup,
        inside: Inside,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<Div>, Div) {
        let look = &page.look;
        let Inside {
            columns,
            wide,
            inset,
            is_ghost,
            ..
        } = inside;
        let is_edited = page.is_arranging && !is_ghost;
        let mut runs: Vec<(Kind, Vec<Div>)> = Vec::new();
        for (at, item) in &shown.items {
            let (kind, view) = match item {
                ShownItem::Control(control) if control.is_number() => {
                    let look = control.look(look);
                    let span = control.placed.own.span;
                    let room = numbers::spanned(wide, columns, span);
                    let number = self.number_of(control);
                    let view = if page.is_arranging || is_ghost {
                        self.number_drawn(&look, number, room, cx)
                    } else {
                        self.number_view(&look, number, room, window, cx)
                    };
                    (
                        Kind::Number,
                        view.when(columns > 1, |view| view.w(dp(room))),
                    )
                }
                ShownItem::Control(control) => {
                    let is_cell = inside.has_cells && page.is_cell(control);
                    let view = self.control_piece(page.context, look, control, cx);
                    let room = page.grid.width(usize::from(control.placed.own.span));
                    let is_wide = control.placed.own.span > 1;
                    let kind = if is_cell { Kind::Cell } else { Kind::Natural };
                    let view = div().child(view);
                    (kind, view.when(is_cell || is_wide, |s| s.w(dp(room))))
                }
                ShownItem::Heading(text) => {
                    let text = SharedString::from((*text).clone());
                    (Kind::Heading, item_heading(look, text))
                }
                ShownItem::Space => (Kind::Space, item_space(look, is_edited)),
            };
            let view = view.flex_shrink_0().max_w_full();
            let view = if is_edited {
                self.editable(page.context, shown, *at, item, view, cx)
            } else {
                view
            };
            match runs.last_mut() {
                Some((last, run)) if *last == kind => run.push(view),
                _ => runs.push((kind, vec![view])),
            }
        }
        let title = shown.title(page.is_arranging);
        let has_title = !(shown.group.title.is_empty() && shown.has_numbers())
            && page.has_titles
            && (look.columns == 0 || !title.is_empty());
        let heading = (page.is_arranging || has_title).then(|| {
            self.group_title(title, shown.on())
                .when(inset > 0., |s| s.pl(dp(inset)))
        });
        // An empty one needs something to drop on.
        let least = page.is_arranging && runs.is_empty();
        let content = flow(runs, look, (columns, wide), inset)
            .when(least, |s| s.min_h(dp(f32::from(look.height))));
        (heading, content)
    }

    /// A number with everything that is shown of it.
    fn number_of<'a>(&self, shown: &'a Shown) -> numbers::Number<'a> {
        let index = shown.placed.known.index;
        let draft = (self.workspace.features.iter())
            .find(|feature| feature.context == shown.context)
            .and_then(|feature| feature.inputs.get(index));
        numbers::Number {
            context: shown.context,
            index,
            command: shown.command(),
            name: shown.name(),
            color: shown.color(),
            icon: self.chosen_icon(&shown.placed.known.thing, 16.),
            value: &shown.value,
            draft: draft.cloned().unwrap_or_default(),
            ready: shown.ready,
        }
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
            on: match look {
                Tile::Switch(on) => Some(on),
                Tile::Button => None,
            },
            is_harmful: is_harmful(&name),
            ..Piece::press(id, name, ready)
        };
        (piece.button(&Look::default(), cx)).on_click(
            cx.listener(move |this, _, window, cx| this.action(action.clone(), window, cx)),
        )
    }

    pub(in crate::app) fn group_title(&self, title: impl Into<SharedString>, on: usize) -> Div {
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
        page: FeatureContext,
        look: &Look,
        shown: &Shown,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let known = shown.placed.known;
        let (context, index) = (shown.context, known.index);
        // Those of other pages have places of the same numbers.
        let id = |what: &str| -> SharedString {
            if context == page {
                format!("{what}-{index}").into()
            } else {
                format!("{what}-{:?}-{index}", context.section).into()
            }
        };
        let look = &shown.look(look);
        let keys = (look.hotkeys)
            .then(|| self.hotkey_of(context, shown.command()))
            .flatten();
        let piece = Piece {
            id: id("control"),
            name: shown.name(),
            on: shown.is_switch().then(|| shown.is_on()),
            ready: shown.ready,
            is_harmful: is_harmful(known.name_on(context.section)),
            keys,
            color: shown.color(),
            icon: self.chosen_icon(&known.thing, 16.),
        };
        let action = Action::Control(context, index, false);
        let full = shown.command().to_string();
        let is_wide = shown.placed.own.span > 1;
        let button = (piece.button(look, cx).accessibility_label(full))
            .when(is_wide, |button| button.w_full())
            .on_click(
                cx.listener(move |this, _, window, cx| this.action(action.clone(), window, cx)),
            );
        let copy = self.copied_command(context, shown.command());
        let desktop = cx.entity();
        div()
            .id(id("tile"))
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
                Some(text) => {
                    div()
                        .id(id("tile-menu"))
                        .flex_shrink_0()
                        .child(tile.w_full().context_menu(move |menu, _, _| {
                            menu.item(Self::menu_action(
                                &desktop,
                                "Copy CLI command",
                                Action::Go(Destination::Copy(text.clone())),
                            ))
                        }))
                }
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
                        keys: (look.hotkeys && at == 0).then(|| "F1".into()),
                        ..Piece::switch(format!("sample-{at}"), name, sample.0[at], true)
                    };
                    let button = piece.button(look, cx);
                    let button = match click {
                        Some(click) => button.on_click(cx.listener(move |this, _, window, cx| {
                            this.action(click(at), window, cx)
                        })),
                        None => button.tab_stop(false),
                    };
                    div()
                        .flex_shrink_0()
                        .when(is_cell, |view| view.w(dp(grid.tile)))
                        .child(button)
                });
                let kind = if is_cell { Kind::Cell } else { Kind::Natural };
                let switches = flow(vec![(kind, switches.collect())], look, (1, 0.), inset);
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
                is_harmful: is_harmful(name),
                ..Piece::press(name, name, true)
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
        let number = |name: &'static str, value: &'static str, share, is_stat| {
            let number = numbers::Drawn {
                name: name.into(),
                value: value.into(),
                share: Some(share),
                is_stat,
                color: None,
                icon: None,
            };
            numbers::drawn(look, number, wide, cx).w(dp(wide))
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

/// A heading between the controls of a group.
fn item_heading(look: &Look, text: SharedString) -> Div {
    label(text)
        .text_size(dp((f32::from(look.text) - 1.).max(11.)))
        .font_weight(FontWeight::MEDIUM)
        .text_color(MUTED.rgb())
        .truncate()
        .w_full()
        .min_h(dp(20.))
}

/// Room between the controls of a group. Only while a page is edited there is
/// something to see.
fn item_space(look: &Look, is_edited: bool) -> Div {
    let line = is_edited.then(|| div().h(px(1.)).w_full().bg(BORDER.rgb()));
    row()
        .w_full()
        .h(dp(f32::from(look.space) + 8.))
        .children(line)
}

/// Everything in a group, one after the other: those of one width in columns,
/// and the others beside each other. `inset` is what those in columns keep from
/// their edge.
fn flow(
    mut runs: Vec<(Kind, Vec<Div>)>,
    look: &Look,
    (columns, wide): (usize, f32),
    inset: f32,
) -> Div {
    let space = f32::from(look.space);
    let is_mixed = runs.len() > 1;
    let wide_line = numbers::spanned(wide, columns, columns as u8) + inset * 2.;
    let line = |(kind, run): (Kind, Vec<Div>)| {
        // Without toggles that line up, there has to be something in between.
        let gap = if kind == Kind::Cell {
            space
        } else {
            space.max(4.)
        };
        let inset = if kind == Kind::Cell { 0. } else { inset };
        match kind {
            Kind::Cell | Kind::Natural => {
                (div().flex().flex_wrap().px(dp(inset)).gap(dp(gap))).children(run)
            }
            Kind::Number => (div().px(dp(inset)))
                .when(is_mixed, |line| line.max_w(dp(wide_line)))
                .child(numbers::beside(look, columns, wide, run)),
            Kind::Heading | Kind::Space => column().px(dp(inset)).children(run),
        }
    };
    if runs.len() == 1 {
        return line(runs.remove(0));
    }
    column()
        .gap(dp(space.max(4.)))
        .children(runs.into_iter().map(line))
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
