use super::*;

impl Desktop {
    pub(super) fn events_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        use veyveytool_core::events::Action as Log;
        // The service keeps its logging flag across process loss; without a
        // connection nothing is being recorded.
        let recording = self.snapshot.logging && self.snapshot.connection.is_some();
        let errors = self.feedback.errors.clone();
        let events = self.snapshot.events.clone();
        let total = events.len() + errors.len();
        let mut view = column().flex_1().min_h_0().gap_1().child(
            row()
                .gap_2()
                .pb_2()
                .child(self.button(
                    "log-toggle",
                    if self.snapshot.logging {
                        "Stop logging"
                    } else {
                        "Start logging"
                    },
                    Action::Log(Log::Toggle),
                    self.connected(),
                    cx,
                ))
                .child(self.button(
                    "log-clear",
                    "Clear history",
                    Action::Log(Log::Clear),
                    self.connected() && !self.snapshot.events.is_empty(),
                    cx,
                ))
                .child(self.button(
                    "log-duplicates",
                    if self.snapshot.duplicates {
                        "Hide duplicates"
                    } else {
                        "Show duplicates"
                    },
                    Action::Log(Log::Duplicates),
                    self.connected(),
                    cx,
                ))
                .child(self.button(
                    "log-export",
                    "Export flags",
                    Action::Log(Log::Export),
                    self.connected() && !self.snapshot.events.is_empty(),
                    cx,
                ))
                .when(!errors.is_empty(), |row| {
                    row.child(
                        Button::new("log-clear-errors")
                            .label("Clear errors")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.clear_errors();
                                cx.notify();
                            })),
                    )
                })
                .child(div().flex_1())
                .child(
                    row()
                        .gap_2()
                        .items_center()
                        .when(recording, |row| {
                            row.child(div().size(px(8.)).rounded_full().bg(rgb(0xf85149)))
                        })
                        .child(muted(format!(
                            "{} · {} {}",
                            if recording { "Recording" } else { "Stopped" },
                            total,
                            if total == 1 { "event" } else { "events" }
                        ))),
                ),
        );
        let filter = self.workspace.feature().filter.trim().to_lowercase();
        // A flag-only log needs no index until a filter is applied.
        let matches = (!filter.is_empty() || !errors.is_empty()).then(|| {
            let history = std::sync::Arc::downgrade(&events);
            if let Some(((cached, query), rows)) = &self.feedback.event_matches
                && cached.ptr_eq(&history)
                && query == &filter
            {
                return rows.clone();
            }
            let matches = |text: &str| filter.split_whitespace().all(|word| text.contains(word));
            let mut rows = Vec::new();
            let mut pending = errors
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, error)| filter.is_empty() || matches(&error.filter_text()))
                .peekable();
            for (index, event) in events.iter().enumerate().rev() {
                while let Some((i, _)) = pending.next_if(|(_, e)| e.at_ms >= event.at_ms) {
                    rows.push(LogRow::Error(i));
                }
                if filter.is_empty()
                    || matches(&format!(
                        "{} {} {}",
                        veyveytool_core::events::clock(event.at_ms),
                        event.flag,
                        if event.state {
                            "set true"
                        } else {
                            "clear false"
                        }
                    ))
                {
                    rows.push(LogRow::Event(index));
                }
            }
            rows.extend(pending.map(|(i, _)| LogRow::Error(i)));
            let rows = std::rc::Rc::new(rows);
            self.feedback.event_matches = Some(((history, filter.clone()), rows.clone()));
            rows
        });
        let danger = Theme::global(cx).danger;
        let count = matches.as_ref().map_or(events.len(), |m| m.len());
        let connected = self.connected();
        let entity = cx.entity();
        let scroll = self.ui.lists.entry("events".into()).or_default().clone();
        let list = uniform_list(
            "events-list",
            count,
            cx.processor(
                move |_, range: std::ops::Range<usize>, _: &mut Window, _: &mut Context<Self>| {
                    range
                        .filter_map(|row| match &matches {
                            Some(matches) => matches.get(row).copied(),
                            None => events.len().checked_sub(row + 1).map(LogRow::Event),
                        })
                        .map(|entry| {
                            let entity = entity.clone();
                            let index = match entry {
                                LogRow::Event(i) => i,
                                LogRow::Error(i) => {
                                    let error = errors[i].clone();
                                    return row()
                                        .id(("error", i))
                                        .w_full()
                                        .h(px(ROW_HEIGHT))
                                        .gap_4()
                                        .border_b_1()
                                        .border_color(rgb(DIVIDER))
                                        .child(
                                            muted(veyveytool_core::events::clock(error.at_ms))
                                                .w(px(100.)),
                                        )
                                        .child(label("Error").text_color(danger))
                                        .child(
                                            label(error.message.clone())
                                                .flex_1()
                                                .min_w_0()
                                                .truncate(),
                                        )
                                        .child(
                                            Button::new(("copy-error", i))
                                                .ghost()
                                                .label("Copy diagnostics")
                                                .on_click(move |_, _, cx| {
                                                    entity.update(cx, |this, cx| {
                                                        this.copy_diagnostics(&error, cx)
                                                    })
                                                }),
                                        )
                                        .into_any_element();
                                }
                            };
                            let event = events[index];
                            row()
                                .id(("event", index))
                                .w_full()
                                .h(px(ROW_HEIGHT))
                                .gap_4()
                                .border_b_1()
                                .border_color(rgb(DIVIDER))
                                .child(
                                    muted(veyveytool_core::events::clock(event.at_ms)).w(px(100.)),
                                )
                                .child(label(event.flag.to_string()).flex_1())
                                .child(if event.state { "Set" } else { "Clear" })
                                .child(
                                    gpui::component::button::Button::new(("exclude", index))
                                        .label("Exclude flag")
                                        .ghost()
                                        .disabled(!connected)
                                        .on_click(move |_, window, cx| {
                                            entity.update(cx, |this, cx| {
                                                this.action(
                                                    Action::Log(Log::Exclude(event.flag)),
                                                    window,
                                                    cx,
                                                )
                                            })
                                        }),
                                )
                                .into_any_element()
                        })
                        .collect()
                },
            ),
        )
        .track_scroll(&scroll)
        .h_full();
        if count == 0 {
            view = view.child(muted(if !filter.is_empty() && total > 0 {
                "No events match"
            } else if recording {
                "Waiting for the first event"
            } else {
                "No events recorded"
            }));
        }
        view.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(list)
                .vertical_scrollbar(&scroll),
        )
        .into_any_element()
    }
}
