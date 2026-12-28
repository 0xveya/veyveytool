//! Everything to open, in one list for the keyboard.
use super::*;
use crate::app::home::Row;

const LINE: f32 = 40.;

impl Desktop {
    pub(super) fn home_launcher(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "inspector")]
        self.ensure_bosses(self.context().game, cx);
        self.refresh_launcher();
        // Nothing else is being typed in, so what's typed is for this.
        if self.ui.palette.is_none() && self.ui.focus.is_focused(window) {
            cx.defer_in(window, |this, window, cx| {
                this.focus_field(Field::Launcher, window, cx);
            });
        }
        let query = self.home.launcher.query.clone();
        let search = self
            .input(
                self.context(),
                Field::Launcher,
                query,
                "Search everything",
                window,
                cx,
            )
            .large()
            .prefix(icon("search").text_color(MUTED.rgb()))
            .cleanable(true);
        let rows = self.home.launcher.rows.clone();
        let mut lines = Vec::new();
        let mut group = "";
        for (index, row) in rows.iter().enumerate() {
            let is_first = row.group != group;
            group = row.group;
            lines.push(self.launcher_row(index, row, is_first, cx));
        }
        let scroll = self.ui.scrolls.entry("home-launcher".into()).or_default();
        let scroll = scroll.clone();
        let list = column().relative().flex_1().min_h_0().child(
            div()
                .id("home-launcher")
                .flex()
                .flex_col()
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .vertical_scrollbar(&scroll)
                .children(lines),
        );
        let is_empty = rows.is_empty();
        column()
            .flex_1()
            .items_center()
            .px_4()
            .pb_4()
            .child(
                column()
                    .flex_1()
                    .w_full()
                    .max_w(dp(720.))
                    .gap_2()
                    .child(self.launcher_state())
                    .child(search)
                    .when(is_empty, |page| page.child(muted("No matches").p_2()))
                    .child(list),
            )
            .into_any_element()
    }

    /// The character and the save file of the game that is open.
    fn launcher_state(&self) -> Div {
        let is_open = self.has_saves_of(self.context().game);
        let file = is_open.then(|| self.saves.save_file_name()).flatten();
        let level = self.snapshot.player_loaded && self.snapshot.connection.is_some();
        let state = match (&self.snapshot.connection, level) {
            (None, _) => "Not attached",
            (Some(_), false) => "No character loaded",
            (Some(_), true) => "In the game",
        };
        row()
            .gap_4()
            .px_2()
            .pt_2()
            .child(muted(state))
            .child(div().flex_1())
            .children(file.map(|file| {
                row()
                    .gap_2()
                    .child(icon("saves").size(dp(14.)).text_color(MUTED.rgb()))
                    .child(muted(file).truncate())
            }))
    }

    /// Shown for what is pinned, and where the pointer or the selection is. The
    /// others keep the room for it, so that the lines are alike.
    fn launcher_pin(
        &self,
        index: usize,
        row_of: &Row,
        is_selected: bool,
        cx: &Context<Self>,
    ) -> Div {
        let is_pinned = row_of.is_pinned;
        let tip = if is_pinned {
            "Unpin · Ctrl+D"
        } else {
            "Pin · Ctrl+D"
        };
        let button = row_of.thing.clone().map(|thing| {
            let pin = Action::Home(HomeAction::Pin(thing));
            self.icon_button(format!("home-pin-{index}"), "pin", tip, pin, true, cx)
                .small()
                .selected(is_pinned)
        });
        row()
            .w(dp(24.))
            .flex_shrink_0()
            .justify_center()
            .when(!is_pinned && !is_selected, |s| {
                s.opacity(0.).group_hover("home-launch", |s| s.opacity(1.))
            })
            .children(button)
    }

    fn launcher_row(
        &self,
        index: usize,
        row_of: &Row,
        is_first: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let is_selected = index == self.home.launcher.selected;
        let item = &row_of.item;
        let pin = self.launcher_pin(index, row_of, is_selected, cx);
        let line = row()
            .id(("home-launch", index))
            .group("home-launch")
            .h(dp(LINE))
            .px_3()
            .gap_3()
            .rounded_md()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(item.title.clone())
            .when(is_selected, |s| s.bg(ACCENT.alpha(0x26)))
            .when(!is_selected, |s| s.hover(|s| s.bg(HOVER.rgb())))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.action(Action::Home(HomeAction::Launch(index)), window, cx);
            }))
            .child(
                icon(row_of.icon)
                    .flex_shrink_0()
                    .text_color(if is_selected {
                        ACCENT.rgb()
                    } else {
                        MUTED.rgb()
                    }),
            )
            .child(label(item.title.clone()).truncate())
            .child(
                muted(item.detail.clone())
                    .flex_1()
                    .text_right()
                    .text_size(dp(12.))
                    .truncate(),
            )
            .child(pin);
        // One element for a row and its heading, so that it scrolls to it.
        column()
            .flex_shrink_0()
            .when(is_first && !row_of.group.is_empty(), |s| {
                s.child(heading(row_of.group).px_3().pt_3().pb_1())
            })
            .child(line)
            .into_any_element()
    }
}
