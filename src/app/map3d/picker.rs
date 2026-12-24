//! The fuzzy map picker over the 3D viewport.
use super::*;

/// Rows listed at once; a query finds the others.
const MAX_ROWS: usize = 200;

#[derive(Default)]
pub(super) struct MapPicker {
    pub(super) open: bool,
    /// The game whose maps are listed.
    title: Option<Title>,
    /// The search field and the window it was made in, which drives it.
    input: Option<(gpui::WindowId, Entity<InputState>, Subscription)>,
    query: String,
    cursor: usize,
    focus_pending: bool,
    scroll: ScrollHandle,
}

impl MapPicker {
    /// Opens with an empty query; the input takes focus on the next frame.
    pub(super) fn show(&mut self) {
        self.open = true;
        self.query.clear();
        self.cursor = 0;
        self.focus_pending = true;
    }

    fn move_cursor(&mut self, count: usize, down: bool) {
        if count > 0 {
            self.cursor = next_row(self.cursor, count, down);
            self.scroll.scroll_to_item(self.cursor);
        }
    }
}

/// The row above or below `row` in a list of `count`, wrapping at the ends.
fn next_row(row: usize, count: usize, down: bool) -> usize {
    if down {
        (row + 1) % count
    } else {
        row.checked_sub(1).unwrap_or(count - 1)
    }
}

/// Matches found out of all maps; just the total without a query.
fn count_label(query: &str, matches: usize, total: usize) -> String {
    if query.trim().is_empty() {
        format!("{total}")
    } else {
        format!("{matches}/{total}")
    }
}

impl Desktop {
    /// Floating fuzzy-searchable map picker overlay inside the 3D viewport.
    pub(super) fn map3d_picker_overlay(
        &mut self,
        title: Title,
        maps: &[MapInfo],
        current_map: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.maps.map3d.picker.open {
            return None;
        }
        self.maps.map3d.picker.title = Some(title);
        let input = self.map3d_picker_input(window, cx);
        let picker = &mut self.maps.map3d.picker;
        let filtered = fuzzy_filter_maps(maps, &picker.query);
        let count_text = count_label(&picker.query, filtered.len(), maps.len());
        let rows = filtered.len().min(MAX_ROWS);
        picker.cursor = picker.cursor.min(rows.saturating_sub(1));

        let mut list = column()
            .id("map3d-picker-list")
            .track_scroll(&picker.scroll)
            .overflow_y_scroll()
            .max_h(dp(360.))
            .gap(dp(2.))
            .p_1();
        if filtered.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .py_3()
                    .child(muted("No matching maps").text_size(dp(12.))),
            );
        }
        for (row, &index) in filtered.iter().take(rows).enumerate() {
            let info = &maps[index];
            list = list.child(self.map3d_picker_row(title, row, info, info.id == current_map, cx));
        }

        let picker_card = div()
            .id("map3d-picker-card")
            .absolute()
            .top_2()
            .left_2()
            .w(dp(360.))
            .rounded_lg()
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(rgb(BORDER))
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                match e.keystroke.key.as_str() {
                    "escape" => this.close_map3d_picker(window, cx),
                    key @ ("down" | "up") => {
                        let picker = &mut this.maps.map3d.picker;
                        picker.move_cursor(rows, key == "down");
                        cx.stop_propagation();
                        cx.notify();
                    }
                    _ => {}
                }
            }))
            .child(
                row()
                    .gap_2()
                    .items_center()
                    .p_2()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(Input::new(&input).small().flex_1())
                    .child(muted(count_text).text_size(dp(11.))),
            )
            .child(list);

        Some(
            div()
                .id("map3d-picker-backdrop")
                .absolute()
                .inset_0()
                .bg(rgba(0x00000040))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.close_map3d_picker(window, cx)),
                )
                .child(picker_card)
                .into_any_element(),
        )
    }

    fn map3d_picker_row(
        &self,
        title: Title,
        row: usize,
        info: &MapInfo,
        is_current: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let accent = self.ui.appearance.accent();
        let map_id = info.id.clone();
        let display_name = info.name.clone().unwrap_or_else(|| info.id.clone());
        div()
            .id(SharedString::from(format!("map3d-pick-row-{row}")))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py(dp(5.))
            .rounded(dp(4.))
            .cursor_pointer()
            .bg(if row == self.maps.map3d.picker.cursor {
                rgba(0xffffff18)
            } else {
                rgba(0x00000000)
            })
            .hover(|s| s.bg(rgba(0xffffff14)))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.map3d_action(Map3dAction::SelectMap(title, map_id.clone()), cx);
                this.maps.map3d.focus_in(window, cx);
            }))
            .child(div().size(dp(6.)).rounded_full().bg(if is_current {
                rgb(accent)
            } else {
                rgba(0x00000000)
            }))
            .child(
                label(display_name)
                    .text_size(dp(12.5))
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .when(info.name.is_some(), |el| {
                el.child(muted(info.id.clone()).text_size(dp(11.)))
            })
    }

    /// The search input, created once in a window, emptied and focused when the picker opens.
    fn map3d_picker_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let id = window.window_handle().window_id();
        let picker = &mut self.maps.map3d.picker;
        picker.input.take_if(|(made_in, ..)| *made_in != id);
        let (_, input, _) = picker.input.get_or_insert_with(|| {
            // Another window's field goes on where the last one was.
            let query = picker.query.clone();
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("Search maps by name or ID…")
                    .default_value(query)
            });
            input.update(cx, |input, cx| input.focus(window, cx));
            let sub = cx.subscribe_in(
                &input,
                window,
                |this, state, event, window, cx| match event {
                    InputEvent::Change => {
                        let picker = &mut this.maps.map3d.picker;
                        picker.query = state.read(cx).value().to_string();
                        picker.cursor = 0;
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.map3d_pick_at_cursor(window, cx),
                    _ => {}
                },
            );
            (id, input, sub)
        });
        let input = input.clone();
        if std::mem::take(&mut picker.focus_pending) {
            input.update(cx, |st, cx| {
                if !st.value().is_empty() {
                    st.set_value("", window, cx);
                }
                st.focus(window, cx);
            });
        }
        input
    }

    fn map3d_pick_at_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = &self.maps.map3d.picker;
        let Some(title) = picker.title else {
            return;
        };
        let Some(catalog) = self.inspector_catalog_arc(title) else {
            return;
        };
        let maps = catalog.maps();
        let matches = fuzzy_filter_maps(&maps, &self.maps.map3d.picker.query);
        let row = self
            .maps
            .map3d
            .picker
            .cursor
            .min(matches.len().saturating_sub(1));
        if let Some(&index) = matches.get(row) {
            self.map3d_action(Map3dAction::SelectMap(title, maps[index].id.clone()), cx);
            self.maps.map3d.focus_in(window, cx);
        }
    }

    fn close_map3d_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.maps.map3d.picker.open = false;
        self.maps.map3d.focus_in(window, cx);
        cx.stop_propagation();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{count_label, next_row};

    #[test]
    fn arrow_keys_wrap_at_both_ends() {
        assert_eq!(next_row(0, 3, true), 1);
        assert_eq!(next_row(2, 3, true), 0);
        assert_eq!(next_row(0, 3, false), 2);
        assert_eq!(next_row(0, 1, false), 0);
        assert_eq!(next_row(0, 1, true), 0);
    }

    #[test]
    fn count_shows_matches_only_while_searching() {
        assert_eq!(count_label("  ", 40, 40), "40");
        assert_eq!(count_label("anor", 2, 40), "2/40");
    }
}
