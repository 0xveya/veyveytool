use super::*;
use choices::searched_with_shift;
use std::{cell::Cell, rc::Rc};

use gpui::component::{
    ElementExt as _, IndexPath,
    menu::PopupMenuItem,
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
            .justify_between()
            .w_full();
        if disabled {
            return button
                .disabled(true)
                .justify_start()
                .tooltip("Detach to switch games")
                .into_any_element();
        }
        let choices = GAMES.map(|game| {
            let go = Action::Go(Destination::Game(game));
            Choice::new(game.to_string(), go).checked(game == selected)
        });
        div()
            .w_full()
            .child(Self::choose_with(
                button,
                Anchor::TopRight,
                choices.into(),
                cx,
            ))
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
        match keys {
            Some(keys) => Self::noted_action(desktop, text, keys, action),
            None => Self::menu_action(desktop, text, action),
        }
    }

    /// [`Self::menu_action`] with small text at the right edge of the menu.
    pub(super) fn noted_action(
        desktop: &Entity<Desktop>,
        text: impl Into<SharedString>,
        note: impl Into<SharedString>,
        action: Action,
    ) -> PopupMenuItem {
        let (text, note) = (text.into(), note.into());
        let desktop = desktop.clone();
        PopupMenuItem::element(move |_, _| {
            row()
                .flex_1()
                .gap_6()
                .justify_between()
                .child(text.clone())
                .child(muted(note.clone()).text_size(dp(12.)))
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
mod section;
pub(super) use section::{Named, SettingsSection};

pub(super) fn card_title(text: impl Into<SharedString>) -> Div {
    label(text)
        .text_size(dp(15.))
        .font_weight(FontWeight::SEMIBOLD)
}

impl Desktop {
    /// Takes over what was picked in a list, by its place in it and its name.
    pub(super) fn choose(
        &mut self,
        (context, kind): (FeatureContext, Selection),
        index: Option<usize>,
        value: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match kind {
            Selection::Camera(super::camera::Choice::Path) => {
                if let Some(name) = value {
                    let command = veyveytool_core::camera::Command::SelectPath(name);
                    self.camera_edit(super::camera::Edit::Send(command), cx);
                }
            }
            Selection::Camera(choice) => self.camera.choose(choice, index),
            Selection::Category => {
                let f = self.workspace.ensure(context);
                f.category = value;
                f.refilter();
            }
            Selection::Modifier => {
                let f = self.workspace.ensure(context);
                f.modifier = index;
                f.affinity = None;
            }
            Selection::Affinity => self.workspace.ensure(context).affinity = index,
            Selection::Tool(group) => {
                if let Some(index) = index {
                    self.ui
                        .tools
                        .insert(format!("{:?}-{group}", context.game), index);
                }
            }
            Selection::Preset(shelf) => {
                if let Some(name) = value {
                    self.choose_preset(shelf, name);
                }
            }
            Selection::FoughtBoss => {
                if let Some(index) = index {
                    self.choose_fought_boss(index, window, cx);
                }
            }
            Selection::Covenant => {
                if let Some(index) = index {
                    self.action(Action::Covenant(index as u8), window, cx);
                }
            }
        }
        cx.notify();
        cx.refresh_windows();
    }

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
                    this.choose((context, kind), index, value.clone(), window, cx);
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
            search: Box::new({
                let desktop = cx.entity();
                move |window, cx| {
                    desktop.update(cx, |this, cx| {
                        this.search_select(&key, (context, kind), window, cx);
                    });
                }
            }),
        }
    }

    /// Searches the choices of a [`Picker`], instead of opening its list.
    fn search_select(
        &mut self,
        key: &str,
        (context, kind): (FeatureContext, Selection),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.ui.selects.get(key) else {
            return;
        };
        let rows = entry.choices.iter().enumerate().map(|(index, name)| {
            let action = Action::Choose(context, kind, index, name.clone());
            Choice::new(name.clone(), action).checked(entry.selected == Some(index))
        });
        let rows: Vec<_> = rows.collect();
        self.search_choices(&rows, window, cx);
    }
}

type Search = Box<dyn Fn(&mut Window, &mut App)>;

#[derive(gpui::IntoElement)]
pub(super) struct Picker {
    select: Select<SearchableVec<String>>,
    longest: SharedString,
    width: Rc<Cell<Pixels>>,
    disabled: bool,
    cleanable: bool,
    search: Search,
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
        let (search, is_ready) = (self.search, !self.disabled);
        let select = self
            .select
            .menu_width(list)
            .disabled(self.disabled)
            .cleanable(self.cleanable);
        searched_with_shift(select, move |window, cx| {
            if is_ready {
                search(window, cx);
            }
        })
        .w_full()
        .h(dp(32.))
        .flex_shrink_0()
        .on_prepaint(move |bounds, _, _| width.set(bounds.size.width))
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
