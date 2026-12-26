use super::*;
use veyveytool_saves::keys::{Command, Window as SavesWindow, WindowCommand};

/// The height of a result: two lines and the room around them.
const RESULT: f32 = 52.;

/// `text` with the parts a query matched in the accent color.
pub(in crate::app) fn marked(
    text: String,
    marks: Vec<std::ops::Range<usize>>,
    accent: u32,
) -> StyledText {
    let marks = marks.into_iter().map(move |range| {
        let style = HighlightStyle {
            color: Some(rgb(accent).into()),
            ..HighlightStyle::default()
        };
        (range, style)
    });
    StyledText::new(text).with_highlights(marks)
}

impl Desktop {
    /// One row of the palette's results.
    fn palette_row(
        &mut self,
        index: usize,
        shown: Option<AnyElement>,
        has_icons: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let accent = ACCENT.get();
        let palette = self.ui.palette.as_mut()?;
        let picks_icon = palette.icons;
        let (title, detail) = if let Some(item) = palette.picked.get(index) {
            let item = &palette.items[*item];
            (item.title.clone(), item.detail.clone())
        } else {
            let entry = *palette.matched.get(index - palette.picked.len())?;
            if palette.history {
                let location = self.workspace.history.get(entry)?;
                (location.label(), "Jump history".to_string())
            } else {
                let entry = palette.index.entries.get(entry)?;
                (entry.label.clone(), entry.detail.clone())
            }
        };
        let found = palette.notes.as_ref().and_then(|notes| notes.marks(index));
        let (in_title, in_detail) = match &mut palette.finder {
            _ if found.is_some() => (found.unwrap_or_default(), Vec::new()),
            Some(finder) if !picks_icon && !palette.query.trim().is_empty() => {
                finder.marks(&title, &detail)
            }
            _ => Default::default(),
        };
        let selected = index == palette.selected;
        let texts = column()
            .w_full()
            .px_1()
            .items_start()
            .child(div().w_full().truncate().line_height(dp(20.)).child(marked(
                title.clone(),
                in_title,
                accent,
            )))
            .when(!detail.is_empty(), |texts| {
                texts.child(
                    div()
                        .w_full()
                        .truncate()
                        .text_color(MUTED.rgb())
                        .text_size(dp(13.))
                        .line_height(dp(17.))
                        .child(marked(detail, in_detail, accent)),
                )
            });
        let button = Button::new(("result", index))
            .ghost()
            .selected(selected)
            .when(selected, |b| b.bg(rgba((accent << 8) | 0x26)))
            .w_full()
            .h(dp(RESULT - 2.))
            .accessibility_label(title)
            .child(
                row()
                    .w_full()
                    .gap_2()
                    .when(has_icons, |line| {
                        // Names line up, whatever is before them.
                        let place = row().size(dp(32.)).flex_shrink_0().justify_center();
                        line.pl_1().child(place.children(shown))
                    })
                    .child(texts),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.action(Action::PaletteRun(index), window, cx)
            }));
        Some(
            div()
                .w_full()
                .h(dp(RESULT))
                .px_2()
                .child(button)
                .into_any_element(),
        )
    }

    /// The icon of what a row of the palette is for, if it has one of its own.
    fn icon_of_row(&mut self, index: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let palette = self.ui.palette.as_ref()?;
        let action = (palette.items.get(*palette.picked.get(index)?)?)
            .action
            .clone();
        if palette.icons {
            return self.choice_icon(&action, index == palette.selected, cx);
        }
        let thing = match action {
            Action::Saves(action) => self.saves_thing(&action)?,
            Action::OpenCustom(id) => icons::workspace(id),
            _ => return None,
        };
        self.chosen_icon(&thing, 24.)
    }

    /// The keys that work in the palette, with what they do.
    fn palette_keys(&self, window: Option<SavesWindow>) -> Vec<(String, &'static str)> {
        let picks_icon = (self.ui.palette.as_ref()).is_some_and(|palette| palette.icons);
        let enter = if picks_icon { "Use" } else { "Open" };
        let mut keys = vec![("↑ ↓".to_owned(), "Navigate"), ("Enter".into(), enter)];
        if let Some(window) = window {
            let config = self.saves.config();
            for (command, name) in [
                (WindowCommand::Create, "New"),
                (WindowCommand::Rename, "Rename"),
                (WindowCommand::Delete, "Delete"),
                (WindowCommand::SetSaveFile, "Save file"),
            ] {
                if let Some(chord) = config.window_key(window, command) {
                    keys.push((chord.to_string(), name));
                }
            }
            if let Some(chord) = config.keys(Command::EnterSearch).next() {
                keys.push((chord.to_string(), "Search"));
            }
        } else if let Some(palette) = &self.ui.palette
            && !picks_icon
        {
            if let Some(notes) = &palette.notes {
                let other = if notes.in_text { "Names" } else { "Text" };
                keys.push(("Ctrl+F".into(), other));
            }
            let prefixes = palette.prefixes().iter();
            keys.extend(prefixes.map(|(sign, name)| ((*sign).to_owned(), *name)));
        }
        keys
    }

    pub(in crate::app) fn palette_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.has_palette(window, cx) {
            return None;
        }
        let palette = self.ui.palette.as_ref()?;
        let query = palette.query.clone();
        let placeholder = palette.placeholder;
        let only_items = palette.only_items;
        // The keys are for the search while it has the focus.
        let picker = (palette.window).filter(|_| self.ui.focus.is_focused(window));
        let count = palette.rows();
        let total_items = palette.items.len();
        let shown_items = palette.picked.len();
        let query_empty = query.trim().is_empty();
        let picks_icon = palette.icons;
        let finds_notes = palette.notes.is_some();
        let count_badge = (only_items && !picks_icon).then(|| {
            if query_empty {
                format!("{total_items}")
            } else {
                format!("{shown_items}/{total_items}")
            }
        });
        let pending_count = palette
            .window
            .and_then(|_| self.saves.pending_count())
            .map(|n| n.to_string());
        let viewport_h = scale::units(window.viewport_size().height);
        let max_rows = ((viewport_h * 0.72 - 104.).max(RESULT * 3.) / RESULT).floor() as usize;
        let visible_rows = count.clamp(1, max_rows.max(3));
        let results_h = if picks_icon || finds_notes {
            // The same while a search runs.
            let most = if finds_notes { 11 } else { 8 };
            dp(max_rows.clamp(3, most) as f32 * RESULT + 16.)
        } else if count == 0 {
            dp(56.)
        } else {
            dp(visible_rows as f32 * RESULT + 16.)
        };
        let input = self.input(
            self.context(),
            Field::Palette,
            query,
            "Search features, games, commands…",
            window,
            cx,
        );
        let key = self.field_key(self.context(), Field::Palette, window);
        if let Some(entry) = self.ui.inputs.get_mut(&key)
            && entry.placeholder.as_ref() != placeholder
        {
            entry.placeholder = placeholder.into();
            entry.state.update(cx, |state, cx| {
                state.set_placeholder(placeholder, window, cx)
            });
        }
        let scroll = self.ui.lists.entry("palette".into()).or_default().clone();
        let notice = picks_icon.then(|| self.icon_notice()).flatten();
        let results = if count == 0 && picks_icon {
            div().into_any_element()
        } else if count == 0 && query_empty {
            div()
                .px_5()
                .py_2()
                .child(muted("Nothing here yet"))
                .into_any_element()
        } else if count == 0 {
            div()
                .p_2()
                .child(self.no_matches(self.context(), Field::Palette, cx))
                .into_any_element()
        } else {
            uniform_list(
                "palette-results",
                count,
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    let icons: Vec<_> = (range.clone())
                        .map(|index| this.icon_of_row(index, cx))
                        .collect();
                    let has_icons = icons.iter().any(Option::is_some);
                    (range.zip(icons))
                        .filter_map(|(index, icon)| this.palette_row(index, icon, has_icons, cx))
                        .collect()
                }),
            )
            .track_scroll(&scroll)
            .h_full()
            .into_any_element()
        };
        let preview = self.note_preview();
        let keys = self.palette_keys(picker).into_iter().map(|(key, name)| {
            row()
                .gap_2()
                .mr_2()
                .child(kbd(key))
                .child(muted(name).text_size(dp(12.)))
        });
        Some(
            div()
                .absolute()
                .inset_0()
                .bg(rgba(0x000000aa))
                .flex()
                .items_start()
                .justify_center()
                .pt(dp(70.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.action(Action::ClosePalette, window, cx)
                    }),
                )
                .child(
                    column()
                        .w(dp(if finds_notes { 1000. } else { 620. }))
                        .max_w(relative(0.92))
                        .max_h(relative(0.84))
                        .bg(SURFACE.rgb())
                        .border_1()
                        .border_color(BORDER.rgb())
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
                                .border_color(BORDER.rgb())
                                .child(icon("search"))
                                .child(div().flex_1().child(input))
                                .children(pending_count.map(kbd))
                                .children(count_badge.map(|c| muted(c).text_size(dp(11.)))),
                        )
                        .child(
                            row()
                                .items_start()
                                .h(results_h)
                                .min_h_0()
                                .child(
                                    div()
                                        .relative()
                                        .map(|list| match finds_notes {
                                            true => list.w(relative(0.45)),
                                            false => list.w_full(),
                                        })
                                        .h_full()
                                        .py_2()
                                        .child(results)
                                        .vertical_scrollbar(&scroll),
                                )
                                .when(finds_notes, |results| {
                                    results.child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .h_full()
                                            .py_3()
                                            .border_l_1()
                                            .border_color(BORDER.rgb())
                                            .overflow_hidden()
                                            .children(preview),
                                    )
                                }),
                        )
                        .child(
                            column()
                                .gap_2()
                                .px_4()
                                .py_2()
                                .border_t_1()
                                .border_color(BORDER.rgb())
                                .child(
                                    row()
                                        .gap_2()
                                        .whitespace_nowrap()
                                        .children(keys)
                                        .child(div().flex_1().min_w_0().children(notice.map(
                                            |(text, is_error)| {
                                                let line = muted(text).text_size(dp(12.));
                                                line.truncate().when(is_error, |line| {
                                                    line.text_color(Theme::global(cx).danger)
                                                })
                                            },
                                        )))
                                        .child(kbd("Esc"))
                                        .child(muted("Close").text_size(dp(12.))),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}
