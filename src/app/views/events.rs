use super::*;

impl Desktop {
    pub(super) fn events_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        use veyveytool_core::events::Action as Log;
        // The service keeps its logging flag across process loss; without a
        // connection nothing is being recorded.
        let recording = self.snapshot.logging && self.snapshot.connection.is_some();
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
                    "Clear",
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
                    "Export",
                    Action::Log(Log::Export),
                    self.connected() && !self.snapshot.events.is_empty(),
                    cx,
                ))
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
                            self.snapshot.events.len(),
                            if self.snapshot.events.len() == 1 {
                                "event"
                            } else {
                                "events"
                            }
                        ))),
                ),
        );
        let filter = self.workspace.feature().filter.trim().to_lowercase();
        let events = self.snapshot.events.clone();
        // Rows to show, newest first: every event, or the filter's matches
        // (computed once per history change and filter).
        let matches: Option<std::rc::Rc<Vec<usize>>> = (!filter.is_empty()).then(|| {
            let key = (
                std::sync::Arc::as_ptr(&events) as usize,
                events.len(),
                filter.clone(),
            );
            match &self.event_matches {
                Some((cached, rows)) if *cached == key => rows.clone(),
                _ => {
                    let rows: Vec<usize> = (0..events.len())
                        .rev()
                        .filter(|&i| {
                            let row = events[i];
                            let text = format!(
                                "{} {} {}",
                                veyveytool_core::events::clock(row.at_ms),
                                row.flag,
                                if row.state { "set true" } else { "clear false" }
                            );
                            filter.split_whitespace().all(|word| text.contains(word))
                        })
                        .collect();
                    let rows = std::rc::Rc::new(rows);
                    self.event_matches = Some((key, rows.clone()));
                    rows
                }
            }
        });
        let count = matches.as_ref().map_or(events.len(), |m| m.len());
        let connected = self.connected();
        let entity = cx.entity();
        let scroll = self.lists.entry("events".into()).or_default().clone();
        let list = uniform_list(
            "events-list",
            count,
            cx.processor(
                move |_, range: std::ops::Range<usize>, _: &mut Window, _: &mut Context<Self>| {
                    range
                        .filter_map(|row| {
                            let index = match &matches {
                                Some(matches) => *matches.get(row)?,
                                None => events.len().checked_sub(row + 1)?,
                            };
                            Some((index, *events.get(index)?))
                        })
                        .map(|(index, event)| {
                            let entity = entity.clone();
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
            view = view.child(muted(
                if !filter.is_empty() && !self.snapshot.events.is_empty() {
                    "No events match"
                } else if recording {
                    "Waiting for the first event"
                } else {
                    "No events recorded"
                },
            ));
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
