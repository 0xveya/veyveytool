use super::*;
use error_log::LoggedError;
use std::{rc::Rc, sync::Arc};
use veyveytool_core::events::{Action as Log, EventRow, clock};

/// How tall a line of the log is.
const LOG_ROW: f32 = 30.;

impl Desktop {
    pub(in crate::app) fn events_view(
        &mut self,
        context: FeatureContext,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // The service keeps its logging flag across process loss; without a
        // connection nothing is being recorded.
        let recording = self.snapshot.logging && self.snapshot.connection.is_some();
        let errors = self.feedback.errors.clone();
        let events = self.snapshot.events.clone();
        let total = events.len() + errors.len();
        let filter = self.workspace.ensure(context).filter.trim().to_lowercase();
        let filtered = !filter.is_empty();
        // A flag-only log needs no index until a filter is applied.
        let matches =
            (filtered || !errors.is_empty()).then(|| self.event_matches(&events, &errors, filter));
        let count = matches.as_ref().map_or(events.len(), |m| m.len());
        let mut view = column()
            .flex_1()
            .min_h_0()
            .px_3()
            .pb_2()
            .child(self.log_toolbar(recording, total, cx));
        if count == 0 {
            view = view.child(muted(if filtered && total > 0 {
                "No events match"
            } else if recording {
                "Waiting for the first event"
            } else {
                "No events recorded"
            }));
        }
        let danger = Theme::global(cx).danger;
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
                        .map(|entry| match entry {
                            LogRow::Event(i) => event_row(i, events[i], connected, entity.clone()),
                            LogRow::Error(i) => error_row(i, &errors[i], danger, entity.clone()),
                        })
                        .collect()
                },
            ),
        )
        .track_scroll(&scroll)
        .h_full();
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

    fn log_toolbar(&self, recording: bool, total: usize, cx: &Context<Self>) -> Div {
        let connected = self.connected();
        let has_events = !self.snapshot.events.is_empty();
        let count = format!("{total} {}", if total == 1 { "event" } else { "events" });
        row()
            .flex_wrap()
            .gap_1()
            .pb_2()
            .child(
                self.button(
                    "log-toggle",
                    if self.snapshot.logging {
                        "Stop"
                    } else {
                        "Record"
                    },
                    Action::Log(Log::Toggle),
                    connected,
                    cx,
                )
                .small()
                .icon(if self.snapshot.logging {
                    icon("stop").size(dp(14.))
                } else {
                    icon("dot").size(dp(14.)).text_color(rgb(0xf85149))
                }),
            )
            .child(
                self.button(
                    "log-duplicates",
                    "Duplicates",
                    Action::Log(Log::Duplicates),
                    connected,
                    cx,
                )
                .small()
                .ghost()
                .selected(self.snapshot.duplicates),
            )
            .child(
                self.button(
                    "log-export",
                    "Export",
                    Action::Log(Log::Export),
                    connected && has_events,
                    cx,
                )
                .small()
                .ghost(),
            )
            .child(
                self.button(
                    "log-clear",
                    "Clear",
                    Action::Log(Log::Clear),
                    connected && has_events,
                    cx,
                )
                .small()
                .ghost(),
            )
            .when(!self.feedback.errors.is_empty(), |row| {
                row.child(
                    Button::new("log-clear-errors")
                        .label("Clear errors")
                        .small()
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.clear_errors();
                            cx.notify();
                        })),
                )
            })
            .when(recording || total > 0, |row| {
                row.child(muted(count).text_size(dp(12.)).ml_auto())
            })
    }

    /// The rows that pass `filter`, worked out again only once the log or the
    /// filter changes.
    fn event_matches(
        &mut self,
        events: &Arc<Vec<EventRow>>,
        errors: &[LoggedError],
        filter: String,
    ) -> Rc<Vec<LogRow>> {
        let history = Arc::downgrade(events);
        if let Some(((cached, query), rows)) = &self.feedback.event_matches
            && cached.ptr_eq(&history)
            && query == &filter
        {
            return rows.clone();
        }
        let shown_errors = errors
            .iter()
            .enumerate()
            .filter(|(_, error)| has_words(&filter, || error.filter_text()))
            .map(|(index, error)| (index, error.at_ms));
        let rows = Rc::new(log_rows(events, shown_errors, &filter));
        self.feedback.event_matches = Some(((history, filter), rows.clone()));
        rows
    }
}

/// Whether the text has every word of `filter`; both are in lowercase.
fn has_words(filter: &str, text: impl FnOnce() -> String) -> bool {
    if filter.is_empty() {
        return true;
    }
    let text = text();
    filter.split_whitespace().all(|word| text.contains(word))
}

/// Events that pass `filter` with `errors` (their places and times) between
/// them, the newest first. Both come in the oldest first.
fn log_rows(
    events: &[EventRow],
    errors: impl DoubleEndedIterator<Item = (usize, i64)>,
    filter: &str,
) -> Vec<LogRow> {
    let mut rows = Vec::new();
    let mut errors = errors.rev().peekable();
    for (index, event) in events.iter().enumerate().rev() {
        while let Some((i, _)) = errors.next_if(|(_, at_ms)| *at_ms >= event.at_ms) {
            rows.push(LogRow::Error(i));
        }
        let text = || {
            format!(
                "{} {} {}",
                clock(event.at_ms),
                event.flag,
                if event.state {
                    "set true"
                } else {
                    "clear false"
                }
            )
        };
        if has_words(filter, text) {
            rows.push(LogRow::Event(index));
        }
    }
    rows.extend(errors.map(|(i, _)| LogRow::Error(i)));
    rows
}

fn log_line(id: impl Into<ElementId>, at_ms: i64) -> Stateful<Div> {
    row()
        .id(id)
        .w_full()
        .h(dp(LOG_ROW))
        .gap_3()
        .group("log-line")
        .child(
            muted(clock(at_ms))
                .text_size(dp(12.))
                .w(dp(84.))
                .flex_shrink_0(),
        )
}

fn event_row(
    index: usize,
    event: EventRow,
    connected: bool,
    desktop: Entity<Desktop>,
) -> AnyElement {
    log_line(("event", index), event.at_ms)
        .child(label(event.flag.to_string()))
        .child(
            Button::new(("exclude", index))
                .label("Exclude")
                .ghost()
                .xsmall()
                .opacity(0.)
                .group_hover("log-line", |s| s.opacity(1.))
                .tab_stop(false)
                .disabled(!connected)
                .on_click(move |_, window, cx| {
                    desktop.update(cx, |this, cx| {
                        this.action(Action::Log(Log::Exclude(event.flag)), window, cx)
                    })
                }),
        )
        .child(div().flex_1())
        .child(if event.state {
            label("Set")
        } else {
            muted("Clear")
        })
        .into_any_element()
}

fn error_row(
    index: usize,
    error: &LoggedError,
    danger: Hsla,
    desktop: Entity<Desktop>,
) -> AnyElement {
    let error = error.clone();
    log_line(("error", index), error.at_ms)
        .child(label("Error").text_color(danger))
        .child(label(error.message.clone()).flex_1().min_w_0().truncate())
        .child(
            Button::new(("copy-error", index))
                .ghost()
                .xsmall()
                .icon(icon("copy").size(dp(14.)))
                .tooltip("Copy diagnostics")
                .accessibility_label("Copy diagnostics")
                .on_click(move |_, _, cx| {
                    desktop.update(cx, |this, cx| this.copy_diagnostics(&error, cx))
                }),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{EventRow, LogRow, has_words, log_rows};

    fn event(at_ms: i64, flag: u32, state: bool) -> EventRow {
        EventRow { at_ms, flag, state }
    }

    #[test]
    fn errors_are_listed_among_events_by_time_newest_first() {
        let events = [event(10, 1, true), event(20, 2, true), event(30, 3, true)];
        let errors = [(0, 5), (1, 20), (2, 25), (3, 40)];
        assert_eq!(
            log_rows(&events, errors.into_iter(), ""),
            [
                LogRow::Error(3),
                LogRow::Event(2),
                LogRow::Error(2),
                LogRow::Error(1),
                LogRow::Event(1),
                LogRow::Event(0),
                LogRow::Error(0),
            ]
        );
        assert_eq!(
            log_rows(&[], errors[..2].iter().copied(), ""),
            [LogRow::Error(1), LogRow::Error(0)]
        );
    }

    #[test]
    fn the_filter_wants_every_word_in_any_order() {
        let events = [
            event(0, 11010, true),
            event(0, 11010, false),
            event(0, 50, true),
        ];
        let rows = |filter: &str| log_rows(&events, std::iter::empty(), filter);
        assert_eq!(rows("set 1101"), [LogRow::Event(0)]);
        assert_eq!(rows("clear"), [LogRow::Event(1)]);
        assert_eq!(rows("true"), [LogRow::Event(2), LogRow::Event(0)]);
        assert_eq!(rows("set clear"), []);
        // The text isn't even made while nothing is typed.
        assert!(has_words("", || unreachable!()));
    }
}
