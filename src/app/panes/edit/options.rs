//! What can be changed about one control or group, beside it.
use super::*;
use veyveytool_core::looks::{Number, Press, Switch};
use veyveytool_placing::MOST_WIDE;
use veyveytool_theme::Role;

const WIDTH: f32 = 320.;
/// Two of them share a line.
const KIND: f32 = 123.;
/// The colors that say something on a control.
const COLORS: [Role; 8] = [
    Role::Accent,
    Role::Good,
    Role::Warning,
    Role::Bad,
    Role::Info,
    Role::Attack,
    Role::Boss,
    Role::You,
];

/// A line of the options: what it's for, and what sets it.
fn option(name: &'static str, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_start()
        .gap_2()
        .child(
            muted(name)
                .w(dp(40.))
                .h(dp(26.))
                .flex()
                .items_center()
                .flex_shrink_0(),
        )
        .child(div().flex_1().min_w_0().child(control))
}

impl Desktop {
    /// The name that is being changed, as far as it's typed.
    pub(in crate::app) fn part_name(&mut self) -> String {
        if let Some(name) = &self.panes.edit.name {
            return name.clone();
        }
        match self.panes.edit.picked.clone() {
            Some(Picked::Item(spot)) => match self.item_at(&spot) {
                Some(controls::Shown::Control(placed)) => placed.name.to_string(),
                Some(controls::Shown::Heading(text)) => text.to_string(),
                _ => String::new(),
            },
            Some(Picked::Group(key)) => {
                let groups = self.edited_groups();
                let group = groups.iter().find(|group| group.key == key);
                group.map_or_else(String::new, |group| match group.is_own {
                    true => group.title.to_string(),
                    false => super::super::arrange::group_label(group).to_string(),
                })
            }
            None => String::new(),
        }
    }

    /// Something else was typed for a name.
    pub(in crate::app) fn name_part(&mut self, name: String, cx: &mut Context<Self>) {
        let context = self.context();
        match self.panes.edit.picked.clone() {
            Some(Picked::Item(spot)) => match self.item_at(&spot) {
                Some(controls::Shown::Control(placed)) => {
                    let id = placed.known.id_on(context.section).to_owned();
                    let typed = Some(name.clone());
                    let own = Own {
                        name: typed.filter(|name| *name.trim() != **self.usual_name(&placed)),
                        ..placed.own
                    };
                    self.change_page(true, cx, |placing, _| placing.set_own(&id, own));
                }
                Some(controls::Shown::Heading(_)) => {
                    self.change_page(true, cx, |placing, groups| {
                        placing.set_heading(groups, (&spot.group, spot.at), &name)
                    });
                }
                _ => {}
            },
            Some(Picked::Group(key)) => {
                let title = if name.trim() == &*key { "" } else { &name };
                self.change_page(true, cx, |placing, _| placing.rename_group(&key, title));
            }
            None => return,
        }
        self.panes.edit.name = Some(name);
    }

    /// What a control is called on this page as it comes.
    fn usual_name<'a>(&self, placed: &'a Placed) -> &'a Arc<str> {
        placed.known.name_on(self.context().section)
    }

    /// The options of what was clicked, below it or where there's room.
    pub(in crate::app) fn part_options(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // An icon is being picked meanwhile, or something else searched for.
        if !self.panes.arranging || self.ui.palette.is_some() {
            return None;
        }
        let picked = self.panes.edit.picked.clone()?;
        let (bounds, options) = match &picked {
            Picked::Item(spot) => {
                let bounds = self.spot_bounds(spot)?;
                let item = self.item_at(spot)?;
                (bounds, self.item_options(spot, item, window, cx))
            }
            Picked::Group(key) => {
                let groups = self.drawn_groups();
                let (_, places) = groups.iter().find(|(other, _)| other == key)?;
                let mut bounds = places.group.get();
                // Below its title.
                bounds.size.height = dp(34.).min(bounds.size.height);
                (bounds, self.group_options(key, window, cx))
            }
        };
        let panel = options
            .id("part-options")
            .occlude()
            .w(dp(WIDTH))
            .p_3()
            .gap_2()
            .rounded_lg()
            .border_1()
            .border_color(BORDER_STRONG.rgb())
            .bg(POPUP.rgb())
            .text_color(TEXT.rgb())
            .shadow_lg()
            .on_mouse_down_out(cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                this.panes.edit.let_go = this.panes.edit.picked.take();
                // The keys aren't for its name any more.
                window.focus(&this.ui.focus, cx);
                cx.notify();
            }));
        let place = gpui::anchored()
            .attach(bounds, Anchor::BottomLeft)
            .offset(point(px(0.), dp(4.)))
            .child(panel);
        Some(gpui::deferred(place).with_priority(2).into_any_element())
    }

    fn part_name_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (context, name) = (self.context(), self.part_name());
        let input = self.input(context, Field::PartName, name, "Name", window, cx);
        div().w_full().child(input.small())
    }

    fn item_options(
        &mut self,
        spot: &Spot,
        item: controls::Shown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let hide = self
            .button(
                "part-hide",
                "Hide",
                Action::EditPage(Edit::Hide(spot.clone())),
                true,
                cx,
            )
            .small()
            .ghost()
            .tooltip("Delete");
        let placed = match item {
            controls::Shown::Control(placed) => placed,
            controls::Shown::Heading(_) => {
                let name = self.part_name_field(window, cx);
                return column()
                    .child(name)
                    .child(row().justify_end().child(hide.label("Delete")));
            }
            controls::Shown::Space => {
                return column().child(row().justify_end().child(hide.label("Delete")));
            }
        };
        let context = self.context();
        let known = placed.known;
        let id = known.id_on(context.section);
        let own = placed.own.clone();
        let look = self.look_of(context);
        let set = |own: Own| Action::EditPage(Edit::Own(id.to_owned(), own));
        let kinds: Vec<(&'static str, bool, Own)> = if known.is_switch() {
            kinds(Switch::ALL, Switch::label, own.switch, |switch| Own {
                switch,
                ..own.clone()
            })
        } else if known.is_number() {
            kinds(Number::ALL, Number::label, own.number, |number| Own {
                number,
                ..own.clone()
            })
        } else {
            kinds(Press::ALL, Press::label, own.press, |press| Own {
                press,
                ..own.clone()
            })
        };
        let kinds = kinds
            .into_iter()
            .enumerate()
            .map(|(index, (name, on, own))| {
                let color = if on { &ACCENT } else { &TEXT };
                let line = row().w_full().text_size(dp(12.)).text_color(color.rgb());
                self.button(format!("part-kind-{index}"), "", set(own), true, cx)
                    .ghost()
                    .w(dp(KIND))
                    .h(dp(26.))
                    .px(dp(6.))
                    .accessibility_label(name)
                    .toggled(on)
                    .when(on, |button| button.bg(ACCENT.alpha(0x2b)))
                    .child(line.child(label(name).truncate()))
            });
        let kinds = row().flex_wrap().children(kinds);
        let span = own.span.max(1);
        let is_alone = look.columns == 1 && known.is_switch();
        let has_width = if known.is_number() {
            look.numbers_beside
        } else {
            !is_alone
        };
        let step = |id, glyph, tip, by: i8| {
            let next = span.saturating_add_signed(by).clamp(1, MOST_WIDE);
            let wider = Own {
                span: next,
                ..own.clone()
            };
            self.icon_button(id, glyph, tip, set(wider), next != span, cx)
                .xsmall()
        };
        let width = has_width.then(|| {
            let width = row()
                .h(dp(26.))
                .gap_1()
                .child(step("part-narrower", "remove", "Narrower", -1))
                .child(label(span.to_string()).w(dp(20.)).text_center())
                .child(step("part-wider", "add", "Wider", 1));
            option("Width", width)
        });
        let colors = COLORS.map(|role| {
            let name = (Role::ALL.iter()).find(|(other, _)| *other == role);
            self.part_color(
                name.map_or("", |(_, name)| name),
                Some(role),
                own.color == Some(role),
                set(Own {
                    color: Some(role),
                    ..own.clone()
                }),
                cx,
            )
        });
        let usual = self.part_color(
            "No color",
            None,
            own.color.is_none(),
            set(Own {
                color: None,
                ..own.clone()
            }),
            cx,
        );
        let colors = row().h(dp(26.)).gap(dp(2.)).child(usual).children(colors);
        let name = self.part_name_field(window, cx);
        column()
            .child(name)
            .child(option("Draw", kinds))
            .children(width)
            .child(option("Color", colors))
            .child(self.item_extras(context, &placed, hide, cx))
    }

    /// The icon and the hotkey of a control, and what takes it off the page.
    fn item_extras(
        &self,
        context: FeatureContext,
        placed: &Placed,
        hide: Button,
        cx: &Context<Self>,
    ) -> Div {
        let known = placed.known;
        let icon_button = {
            let action = Action::ChangeIcon(Rc::new([known.thing.clone()]));
            let chosen = self.chosen_icon(&known.thing, 16.);
            let glyph = chosen.unwrap_or_else(|| icon("image").size(dp(16.)).into_any_element());
            let button = self.button("part-icon", "", action, true, cx).small();
            (button.ghost().accessibility_label("Icon"))
                .child(row().gap_1().child(glyph).child("Icon"))
        };
        let keys = self.hotkey_of(context, known.command);
        let hotkey = (known.command.key()).map(|key| {
            let value = veyveytool_core::action::template_value(known.command);
            // A number has to be told which one.
            let value = value.filter(|value| *value != "VALUE").map(str::to_owned);
            let action = match keys {
                Some(_) => Action::Go(Destination::Settings("Global hotkeys")),
                None => Action::EditPage(Edit::Hotkey(key.to_owned(), value)),
            };
            let button = self
                .button("part-hotkey", "Hotkey", action, true, cx)
                .small();
            let button = button.ghost();
            match keys {
                Some(keys) => button.child(kbd(keys)),
                None => button.icon(icon("keyboard").size(dp(16.))),
            }
        });
        let is_own = placed.own != Own::default();
        let reset = is_own.then(|| {
            let own = Own::default();
            let id = known.id_on(context.section).to_owned();
            let action = Action::EditPage(Edit::Own(id, own));
            self.icon_button("part-reset", "refresh", "As it was", action, true, cx)
                .small()
        });
        row()
            .gap_1()
            .child(icon_button)
            .children(hotkey)
            .children(reset)
            .child(div().flex_1())
            .child(hide)
    }

    fn part_color(
        &self,
        name: &'static str,
        color: Option<Role>,
        is_chosen: bool,
        action: Action,
        cx: &Context<Self>,
    ) -> Button {
        let dot = div().size(dp(14.)).rounded_full().map(|dot| match color {
            Some(role) => dot.bg(rgb(color_of(role))),
            None => dot.border_1().border_color(MUTED.rgb()),
        });
        self.button(format!("part-color-{name}"), "", action, true, cx)
            .ghost()
            .w(dp(22.))
            .h(dp(22.))
            .p_0()
            .rounded_full()
            .toggled(is_chosen)
            .selected(is_chosen)
            .accessibility_label(name)
            .tooltip(name)
            .child(dot)
    }

    fn group_options(
        &mut self,
        key: &Arc<str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let context = self.context();
        let groups = self.edited_groups();
        let own = groups.iter().find(|group| group.key == *key);
        let is_own = own.is_some_and(|group| group.is_own);
        let page = self.panes.pages.page(context);
        if self.panes.edit.is_merging {
            let others = (groups.iter())
                .filter(|group| group.key != *key && !page.is_hidden(&group.key))
                .map(|group| {
                    let action = Action::EditPage(Edit::Merge(key.clone(), group.key.clone()));
                    let name = super::super::arrange::group_label(group);
                    let button = self.button(format!("merge-{}", group.key), "", action, true, cx);
                    (button.ghost().small().w_full())
                        .accessibility_label(name.clone())
                        .child(row().w_full().child(label(name).truncate()))
                });
            let list = div()
                .id("merge-into")
                .max_h(dp(220.))
                .overflow_y_scroll()
                .children(others);
            return column().child(muted("Merge into")).child(list);
        }
        let name = self.part_name_field(window, cx);
        let merge = Action::EditPage(Edit::PickMerge);
        let away = if is_own {
            ("Delete", Action::EditPage(Edit::RemoveGroup(key.clone())))
        } else {
            let hide = super::super::arrange::Arrange::Group {
                context,
                group: key.to_string(),
                shown: false,
            };
            ("Hide", Action::Arrange(hide))
        };
        column().child(name).child(
            row()
                .gap_1()
                .child(
                    self.button("group-merge", "Merge into…", merge, true, cx)
                        .small()
                        .ghost(),
                )
                .child(div().flex_1())
                .child(
                    self.button("group-away", away.0, away.1, true, cx)
                        .small()
                        .ghost(),
                ),
        )
    }
}

/// The ways to draw a kind of control, with the one of the page first: their
/// names, whether that's the one, and the control with it.
fn kinds<T: Copy + PartialEq>(
    all: &[T],
    name: fn(T) -> &'static str,
    chosen: Option<T>,
    own: impl Fn(Option<T>) -> Own,
) -> Vec<(&'static str, bool, Own)> {
    let usual = ("Like the page", chosen.is_none(), own(None));
    let others = all
        .iter()
        .map(|&kind| (name(kind), chosen == Some(kind), own(Some(kind))));
    std::iter::once(usual).chain(others).collect()
}
