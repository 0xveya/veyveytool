use super::*;

impl Desktop {
    pub(in crate::app) fn palette_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let palette = self.palette.as_ref()?;
        let query = palette.query.clone();
        let selected = palette.selected;
        let placeholder = palette.placeholder;
        let only_items = palette.only_items;
        let picked: Vec<_> = palette
            .picked
            .iter()
            .filter_map(|i| palette.items.get(*i))
            .map(|item| (item.title.clone(), item.detail.clone()))
            .collect();
        let offset = picked.len();
        let mut rows: Vec<(usize, String, String)> = picked
            .into_iter()
            .enumerate()
            .map(|(index, (title, detail))| (index, title, detail))
            .collect();
        if !only_items {
            rows.extend(palette.matched.iter().enumerate().map(|(index, entry)| {
                let (title, detail) = if palette.history {
                    let location = self.workspace.history[*entry];
                    (location.label(), "Jump history".to_string())
                } else {
                    let entry = &palette.index.entries[*entry];
                    (entry.label.clone(), entry.detail.clone())
                };
                (offset + index, title, detail)
            }));
        }
        let total_items = palette.items.len();
        let shown_items = offset;
        let query_empty = query.trim().is_empty();
        let count_badge = only_items.then(|| {
            if query_empty {
                format!("{total_items}")
            } else {
                format!("{shown_items}/{total_items}")
            }
        });
        let input = self.input(
            self.context(),
            Field::Palette,
            query,
            "Search features, games, commands…",
            window,
            cx,
        );
        let key = self.field_key(self.context(), Field::Palette, window);
        if let Some(entry) = self.inputs.get_mut(&key)
            && entry.placeholder.as_ref() != placeholder
        {
            entry.placeholder = placeholder.into();
            entry.state.update(cx, |state, cx| {
                state.set_placeholder(placeholder, window, cx)
            });
        }
        let mut results = column().gap_1().p_2();
        if rows.is_empty() {
            results = results.child(self.no_matches(self.context(), Field::Palette, cx));
        }
        for (index, title, detail) in rows {
            results = results.child(
                Button::new(SharedString::from(format!("result-{index}")))
                    .ghost()
                    .selected(index == selected)
                    .w_full()
                    .h(px(48.))
                    .accessibility_label(title.clone())
                    .child(
                        column()
                            .w_full()
                            .gap_1()
                            .items_start()
                            .child(label(title).truncate())
                            .child(muted(detail).truncate()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action(Action::PaletteRun(index), window, cx)
                    })),
            );
        }
        let palette_scroll = self.scrolls.entry("palette".into()).or_default().clone();
        let weak = cx.entity().downgrade();
        Some(
            div()
                .absolute()
                .inset_0()
                .bg(rgba(0x000000aa))
                .flex()
                .justify_center()
                .pt(px(70.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.action(Action::ClosePalette, window, cx)
                    }),
                )
                .child(
                    column()
                        .w(px(620.))
                        .h(px(440.))
                        .bg(rgb(SURFACE))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .rounded_lg()
                        .shadow_lg()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                        .on_scroll(|_, _, cx| cx.stop_propagation())
                        .child(
                            row()
                                .gap_2()
                                .items_center()
                                .p_3()
                                .border_b_1()
                                .border_color(rgb(BORDER))
                                .child(icon("search"))
                                .child(div().flex_1().child(input))
                                .children(count_badge.map(|c| muted(c).text_size(px(11.)))),
                        )
                        .child(
                            div()
                                .id("palette-results")
                                .track_scroll(&palette_scroll)
                                .vertical_scrollbar(&palette_scroll)
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(results),
                        )
                        .child(
                            column()
                                .gap_2()
                                .px_4()
                                .py_2()
                                .border_t_1()
                                .border_color(rgb(BORDER))
                                .child(
                                    row()
                                        .gap_2()
                                        .child(kbd("↑ ↓"))
                                        .child(muted("Navigate").text_size(px(12.)))
                                        .child(kbd("Enter").ml_2())
                                        .child(muted("Open").text_size(px(12.)))
                                        .child(div().flex_1())
                                        .child(kbd("Esc"))
                                        .child(muted("Close").text_size(px(12.))),
                                ),
                        ),
                )
                .on_mouse_up(MouseButton::Left, move |_, _, _| {
                    let _ = &weak;
                })
                .into_any_element(),
        )
    }
}
