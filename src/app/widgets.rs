use super::*;
use std::{cell::Cell, rc::Rc};

use gpui::component::{
    ElementExt as _, IndexPath,
    menu::{DropdownMenu as _, PopupMenuItem},
    select::{SearchableVec, Select, SelectEvent, SelectState},
    text::Text,
    tooltip::Tooltip,
};

#[derive(Clone, Copy, Debug)]
pub(super) enum Selection {
    Camera(camera::Choice),
    Category,
    Modifier,
    Affinity,
    Tool(usize),
    Covenant,
    Preset(veyveytool_core::library::presets::Shelf),
    /// The boss of the Boss stats page.
    FoughtBoss,
}
pub(super) struct SelectEntry {
    state: Entity<SelectState<SearchableVec<String>>>,
    choices: Vec<String>,
    selected: Option<usize>,
    /// The choice that takes the most room.
    longest: SharedString,
    /// How wide the control was last drawn.
    width: Rc<Cell<Pixels>>,
    _subscription: Subscription,
}

/// A tooltip, which stays away while a menu is open: one that was about to
/// come when the menu opened would cover it.
pub(super) fn tip(text: impl Into<Text>, window: &mut Window, cx: &mut App) -> gpui::AnyView {
    let in_menu = |context: &KeyContext| context.contains("PopupMenu");
    if window.context_stack().iter().any(in_menu) {
        return cx.new(|_| gpui::Empty).into();
    }
    Tooltip::new(text).build(window, cx)
}

impl Desktop {
    pub(super) fn game_picker(&self, cx: &Context<Self>) -> AnyElement {
        let selected = self.context().game;
        let disabled = self.snapshot.connection.is_some() || self.practice.pending.is_some();
        let button = Button::new("game-picker")
            .label(selected.to_string())
            .accessibility_label(format!("Game: {selected}"))
            .dropdown_caret(!disabled)
            .justify_between()
            .w_full();
        if disabled {
            return button
                .disabled(true)
                .justify_start()
                .tooltip("Detach to switch games")
                .into_any_element();
        }
        let desktop = cx.entity();
        button
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                for game in GAMES {
                    let desktop = desktop.clone();
                    menu = menu.item(
                        PopupMenuItem::new(game.to_string())
                            .checked(game == selected)
                            .on_click(move |_, window, cx| {
                                desktop.update(cx, |this, cx| {
                                    this.action(Action::Go(Destination::Game(game)), window, cx);
                                });
                            }),
                    );
                }
                menu.min_w(dp(208.))
            })
            .into_any_element()
    }
    pub(super) fn no_matches(
        &self,
        context: FeatureContext,
        field: Field,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.button(
            "clear-unmatched-search",
            "No matches · Clear search",
            Action::ClearSearch(context, field),
            true,
            cx,
        )
        .ghost()
        .small()
        .justify_start()
        .into_any_element()
    }

    /// A popup menu item that dispatches an app action.
    pub(super) fn menu_action(
        desktop: &Entity<Desktop>,
        text: impl Into<SharedString>,
        action: Action,
    ) -> PopupMenuItem {
        let desktop = desktop.clone();
        PopupMenuItem::new(text).on_click(move |_, window, cx| {
            let action = action.clone();
            desktop.update(cx, |this, cx| this.action(action, window, cx));
        })
    }

    /// [`Self::menu_action`] with its keys at the right edge of the menu.
    pub(super) fn menu_action_with_keys(
        desktop: &Entity<Desktop>,
        text: &'static str,
        keys: Option<String>,
        action: Action,
    ) -> PopupMenuItem {
        let Some(keys) = keys.map(SharedString::from) else {
            return Self::menu_action(desktop, text, action);
        };
        let desktop = desktop.clone();
        PopupMenuItem::element(move |_, _| {
            row()
                .flex_1()
                .gap_6()
                .justify_between()
                .child(text)
                .child(muted(keys.clone()).text_size(dp(12.)))
        })
        .on_click(move |_, window, cx| {
            let action = action.clone();
            desktop.update(cx, |this, cx| this.action(action, window, cx));
        })
    }

    /// Icon-only ghost button. The tooltip doubles as the accessible name so
    /// secondary actions stay discoverable without adding text clutter.
    pub(super) fn icon_button(
        &self,
        id: impl Into<SharedString>,
        glyph: &str,
        tooltip: impl Into<SharedString>,
        action: Action,
        enabled: bool,
        cx: &Context<Self>,
    ) -> Button {
        let tooltip = tooltip.into();
        self.button(id, "", action, enabled, cx)
            .ghost()
            .icon(icon(glyph))
            .accessibility_label(tooltip.clone())
            .tooltip(tooltip)
    }
}

/// Lets what scrolls fade out at an edge it goes on past, in the color behind
/// it. Goes over a container of the same size.
pub(super) fn scroll_fades(scroll: &ScrollHandle, back: u32) -> impl IntoElement + use<> {
    const FADE: f32 = 36.;
    let scroll = scroll.clone();
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let height = px(FADE * scale::factor()).min(bounds.size.height / 2.);
            let above = -scroll.offset().y;
            let below = scroll.max_offset().y - above;
            let size = gpui::size(bounds.size.width, height);
            for (hidden, top, turn) in [
                (above, bounds.top(), 180.),
                (below, bounds.bottom() - height, 0.),
            ] {
                if hidden < px(1.) {
                    continue;
                }
                let strength = (hidden / height).min(1.);
                let fade = gpui::linear_gradient(
                    turn,
                    gpui::linear_color_stop(rgb(back).opacity(strength), 0.),
                    gpui::linear_color_stop(rgb(back).opacity(0.), 1.),
                );
                let at = gpui::Bounds::new(gpui::point(bounds.left(), top), size);
                window.paint_quad(gpui::fill(at, fade));
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

fn key_row(keys: &'static str, desc: &'static str) -> Div {
    row()
        .gap_2()
        .items_center()
        .justify_between()
        .py(dp(2.))
        .child(
            div()
                .px(dp(5.))
                .py(dp(1.))
                .rounded(dp(3.))
                .bg(TEXT.alpha(0x12))
                .border_1()
                .border_color(BORDER.rgb())
                .text_size(dp(11.))
                .text_color(TEXT.rgb())
                .whitespace_nowrap()
                .child(keys),
        )
        .child(muted(desc).text_size(dp(11.5)).whitespace_nowrap())
}

/// Keys and what they do, below a heading.
pub(super) fn key_column(title: &'static str, keys: &[(&'static str, &'static str)]) -> Div {
    column()
        .flex_1()
        .gap(dp(3.))
        .child(
            label(title)
                .text_size(dp(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .pb_1(),
        )
        .children(keys.iter().map(|&(keys, desc)| key_row(keys, desc)))
}

/// Top strip shared by every page so titles, height and insets never shift
/// when switching between Home, Practice, Saves and Settings.
pub(super) fn page_header() -> Div {
    row().h(dp(HEADER_HEIGHT)).flex_shrink_0().px_4().gap_3()
}
pub(super) fn page_title(text: impl Into<SharedString>) -> Div {
    label(text)
        .text_size(dp(16.))
        .font_weight(FontWeight::SEMIBOLD)
        .flex_shrink_0()
}
/// Small keyboard-shortcut chip.
pub(super) fn kbd(text: impl Into<SharedString>) -> Div {
    div()
        .flex_shrink_0()
        .px(dp(5.))
        .py(dp(1.))
        .rounded(dp(4.))
        .border_1()
        .border_color(BORDER.rgb())
        .text_size(dp(11.))
        .text_color(MUTED.rgb())
        .child(text.into())
}
pub(super) fn card() -> Div {
    column()
        .gap_3()
        .p_4()
        .bg(SURFACE.rgb())
        .border_1()
        .border_color(BORDER.rgb())
        .rounded_lg()
}
pub(super) fn card_title(text: impl Into<SharedString>) -> Div {
    label(text)
        .text_size(dp(15.))
        .font_weight(FontWeight::SEMIBOLD)
}

/// One subject of the settings: a heading over rows in a box.
pub(super) struct SettingsSection {
    title: SharedString,
    minor: bool,
    /// What the title says when pointed at.
    about: Option<SharedString>,
    actions: Vec<AnyElement>,
    rows: Vec<AnyElement>,
}

impl SettingsSection {
    pub(super) fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            minor: false,
            about: None,
            actions: Vec::new(),
            rows: Vec::new(),
        }
    }

    /// Part of a bigger section that has a heading of its own.
    pub(super) fn minor(mut self) -> Self {
        self.minor = true;
        self
    }

    pub(super) fn about(mut self, text: impl Into<SharedString>) -> Self {
        self.about = Some(text.into());
        self
    }

    /// Something at the end of the heading.
    pub(super) fn action(mut self, element: impl IntoElement) -> Self {
        self.actions.push(element.into_any_element());
        self
    }

    pub(super) fn child(mut self, row: impl IntoElement) -> Self {
        self.rows.push(row.into_any_element());
        self
    }

    pub(super) fn children(mut self, rows: impl IntoIterator<Item = AnyElement>) -> Self {
        self.rows.extend(rows);
        self
    }

    /// What's named on the left and set on the right.
    pub(super) fn setting(self, name: impl Into<SharedString>, control: impl IntoElement) -> Self {
        self.child(
            row()
                .gap_4()
                .child(label(name).flex_1().truncate())
                .child(control),
        )
    }

    pub(super) fn view(mut self) -> Div {
        let rows = (std::mem::take(&mut self.rows).into_iter())
            .enumerate()
            .map(|(index, line)| {
                column()
                    .justify_center()
                    .min_h(dp(46.))
                    .px_4()
                    .py_2()
                    .when(index > 0, |line| {
                        line.border_t_1().border_color(DIVIDER.rgb())
                    })
                    .child(line)
            });
        column().gap_2().child(self.heading()).child(
            column()
                .rounded_lg()
                .bg(SURFACE.rgb())
                .children(rows.collect::<Vec<_>>()),
        )
    }

    /// Only the heading, for sections in it.
    pub(super) fn heading(self) -> Div {
        let title = if self.minor {
            muted(self.title).text_size(dp(12.))
        } else {
            row()
                .flex_1()
                .gap_2()
                .child(card_title(self.title.clone()))
                .children(self.about.map(|about| {
                    div()
                        .id(self.title)
                        .text_color(MUTED.rgb())
                        .child(icon("repeat").size(dp(14.)))
                        .tooltip(move |window, cx| {
                            crate::app::widgets::tip(about.clone(), window, cx)
                        })
                }))
        };
        row()
            .min_h(dp(if self.minor { 18. } else { 30. }))
            .px_1()
            .gap_2()
            .child(title)
            .children(self.actions)
    }
}

impl Desktop {
    pub(super) fn select(
        &mut self,
        target: (FeatureContext, Selection),
        choices: Vec<String>,
        selected: Option<usize>,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Picker {
        let (context, kind) = target;
        let window_id = window.window_handle().window_id();
        let key = format!("{context:?}-{kind:?}-{window_id:?}");
        let rebuild = self
            .ui
            .selects
            .get(&key)
            .is_none_or(|s| s.choices != choices);
        if rebuild {
            let state = cx.new(|cx| {
                SelectState::new(
                    SearchableVec::new(choices.clone()),
                    selected.map(IndexPath::new),
                    window,
                    cx,
                )
                .searchable(true)
            });
            let options = choices.clone();
            let subscription =
                cx.subscribe_in(&state, window, move |this, _, event, window, cx| {
                    let SelectEvent::Confirm(value) = event;
                    let index = value
                        .as_ref()
                        .and_then(|value| options.iter().position(|o| o == value));
                    match kind {
                        Selection::Camera(super::camera::Choice::Path) => {
                            if let Some(name) = value.clone() {
                                this.camera_edit(
                                    super::camera::Edit::Send(
                                        veyveytool_core::camera::Command::SelectPath(
                                            name.to_string(),
                                        ),
                                    ),
                                    cx,
                                );
                            }
                        }
                        Selection::Camera(choice) => this.camera.choose(choice, index),
                        Selection::Category => {
                            let f = this.workspace.ensure(context);
                            f.category = value.clone();
                            f.refilter();
                        }
                        Selection::Modifier => {
                            let f = this.workspace.ensure(context);
                            f.modifier = index;
                            f.affinity = None;
                        }
                        Selection::Affinity => this.workspace.ensure(context).affinity = index,
                        Selection::Tool(group) => {
                            if let Some(index) = index {
                                this.ui
                                    .tools
                                    .insert(format!("{:?}-{group}", context.game), index);
                            }
                        }
                        Selection::Preset(shelf) => {
                            if let Some(name) = value.clone() {
                                this.choose_preset(shelf, name.to_string());
                            }
                        }
                        Selection::FoughtBoss => {
                            if let Some(index) = index {
                                this.choose_fought_boss(index, window, cx);
                            }
                        }
                        Selection::Covenant => {
                            if let Some(index) = index {
                                this.action(Action::Covenant(index as u8), window, cx);
                            }
                        }
                    }
                    cx.notify();
                    cx.refresh_windows();
                });
            let longest = choices.iter().max_by_key(|c| c.chars().count());
            self.ui.selects.insert(
                key.clone(),
                SelectEntry {
                    state,
                    longest: longest.cloned().unwrap_or_default().into(),
                    width: Rc::default(),
                    choices,
                    selected,
                    _subscription: subscription,
                },
            );
        }
        let entry = self.ui.selects.get_mut(&key).expect("select inserted");
        if entry.selected != selected {
            entry.state.update(cx, |s, cx| {
                s.set_selected_index(selected.map(IndexPath::new), window, cx)
            });
            entry.selected = selected;
        }
        Picker {
            select: Select::new(&entry.state)
                .placeholder(placeholder)
                .accessibility_label(placeholder),
            longest: entry.longest.clone(),
            width: entry.width.clone(),
            disabled: false,
            cleanable: false,
        }
    }
}

#[derive(gpui::IntoElement)]
pub(super) struct Picker {
    select: Select<SearchableVec<String>>,
    longest: SharedString,
    width: Rc<Cell<Pixels>>,
    disabled: bool,
    cleanable: bool,
}
impl Picker {
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn cleanable(mut self, cleanable: bool) -> Self {
        self.cleanable = cleanable;
        self
    }
}
impl RenderOnce for Picker {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let list = list_width(self.longest, self.width.get(), window);
        let width = self.width;
        div()
            .w_full()
            .h(dp(32.))
            .flex_shrink_0()
            .on_prepaint(move |bounds, _, _| width.set(bounds.size.width))
            .child(
                self.select
                    .menu_width(list)
                    .disabled(self.disabled)
                    .cleanable(self.cleanable),
            )
    }
}

/// How wide the list under a control must be to show `longest` in full. It is
/// never narrower than the control, which is `control` wide.
fn list_width(longest: SharedString, control: Pixels, window: &Window) -> Length {
    // The row's padding and its check mark.
    let around = dp(56.);
    let size = rems(0.875).to_pixels(window.rem_size());
    let run = window.text_style().to_run(longest.len());
    let text = window
        .text_system()
        .shape_line(longest, size, &[run], None)
        .width();
    let needed = (text + around).min(dp(440.));
    if needed > control {
        needed.into()
    } else {
        Length::Auto
    }
}

/// The end of axis `axis` in an orientation gizmo, centered on `(x, y)`.
#[cfg(feature = "viewer3d")]
pub(super) fn axis_tip(
    view: &str,
    name: &'static str,
    axis: usize,
    (x, y): (f32, f32),
    color: u32,
    scale: f32,
) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("{view}-axis-{name}")))
        .absolute()
        .left(px(x - 10. * scale))
        .top(px(y - 10. * scale))
        .size(px(20. * scale))
        .rounded_full()
        .bg(rgb(color))
        .text_color(BG.rgb())
        .text_size(px(11. * scale))
        .font_weight(FontWeight::BOLD)
        .flex()
        .items_center()
        .justify_center()
        .child(name)
        .cursor_pointer()
        .tooltip(move |window, cx| {
            crate::app::widgets::tip(
                match axis {
                    0 => "Right / left · drag to orbit",
                    1 => "Top / bottom · drag to orbit",
                    _ => "Front / back · drag to orbit",
                },
                window,
                cx,
            )
        })
}
