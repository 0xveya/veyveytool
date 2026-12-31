use super::*;

/// One subject of the settings: a heading over rows in a box.
pub(in crate::app) struct SettingsSection {
    title: SharedString,
    /// Another name it can be found and opened by.
    alias: &'static str,
    /// Part of a bigger section that has a heading of its own.
    minor: bool,
    /// What the title says when pointed at.
    about: Option<SharedString>,
    actions: Vec<AnyElement>,
    rows: Vec<Row>,
    parts: Vec<Self>,
    /// What stays next to the rows.
    beside: Option<AnyElement>,
}

struct Row {
    /// What it's found by, if on its own.
    words: SharedString,
    /// Whether that's what the row says.
    is_name: bool,
    view: AnyElement,
    /// Where it's set instead, if not here.
    place: Option<SharedString>,
}

impl Row {
    /// The row, which only shows what's set if that's somewhere else.
    fn view(self, id: SharedString) -> AnyElement {
        let Some(place) = self.place else {
            return self.view;
        };
        let cover = div()
            .id(id)
            .absolute()
            .inset_0()
            .occlude()
            .tooltip(move |window, cx| {
                crate::app::widgets::tip(format!("Set in {place}"), window, cx)
            });
        row()
            .relative()
            .gap_3()
            .capture_key_down(|event, _, cx| {
                if matches!(event.keystroke.key.as_str(), "space" | "enter") {
                    cx.stop_propagation();
                }
            })
            .child(div().flex_1().min_w_0().opacity(0.6).child(self.view))
            .child(icon("lock").size(dp(14.)).text_color(MUTED.rgb()))
            .child(cover)
            .into_any_element()
    }
}

/// Something in the settings, for a list to choose from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) struct Named {
    /// The title of the section it's in.
    pub(in crate::app) section: SharedString,
    pub(in crate::app) name: SharedString,
}

impl SettingsSection {
    pub(in crate::app) fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            alias: "",
            minor: false,
            about: None,
            actions: Vec::new(),
            rows: Vec::new(),
            parts: Vec::new(),
            beside: None,
        }
    }

    pub(in crate::app) fn alias(mut self, name: &'static str) -> Self {
        self.alias = name;
        self
    }

    pub(in crate::app) fn about(mut self, text: impl Into<SharedString>) -> Self {
        self.about = Some(text.into());
        self
    }

    /// Something at the end of the heading.
    pub(in crate::app) fn action(mut self, element: impl IntoElement) -> Self {
        self.actions.push(element.into_any_element());
        self
    }

    /// A row that only shows together with the whole section.
    pub(in crate::app) fn child(self, row: impl IntoElement) -> Self {
        self.found_by("", row)
    }

    /// Something to the right of the rows.
    pub(in crate::app) fn beside(mut self, element: impl IntoElement) -> Self {
        self.beside = Some(element.into_any_element());
        self
    }

    /// A row before all others, which shows whatever is looked for.
    pub(in crate::app) fn first(mut self, row: impl IntoElement) -> Self {
        self = self.child(row);
        self.rows.rotate_right(1);
        self
    }

    /// A row that's found by these words.
    pub(in crate::app) fn found_by(
        self,
        words: impl Into<SharedString>,
        row: impl IntoElement,
    ) -> Self {
        self.row(words.into(), false, row)
    }

    /// A row that says this on the left.
    pub(in crate::app) fn named(
        self,
        name: impl Into<SharedString>,
        row: impl IntoElement,
    ) -> Self {
        self.row(name.into(), true, row)
    }

    fn row(mut self, words: SharedString, is_name: bool, row: impl IntoElement) -> Self {
        self.rows.push(Row {
            words,
            is_name,
            view: row.into_any_element(),
            place: None,
        });
        self
    }

    /// Where the last row is kept in the settings. It can't be changed here if
    /// that's set in Lua.
    pub(in crate::app) fn kept(mut self, path: &str) -> Self {
        if let Some(row) = self.rows.last_mut()
            && let Some(place) = config::layer().place(path)
        {
            row.place = Some(place.to_owned().into());
        }
        self
    }

    /// Smaller sections below the rows of this one.
    pub(in crate::app) fn parts(mut self, parts: impl IntoIterator<Item = Self>) -> Self {
        let parts = parts.into_iter().map(|part| Self {
            minor: true,
            ..part
        });
        self.parts.extend(parts);
        self
    }

    /// What's named on the left and set on the right.
    pub(in crate::app) fn setting(
        self,
        name: impl Into<SharedString>,
        control: impl IntoElement,
    ) -> Self {
        let name = name.into();
        let line = row()
            .gap_4()
            .child(label(name.clone()).flex_1().truncate())
            .child(control);
        self.named(name, line)
    }

    pub(in crate::app) fn is_called(&self, name: &str) -> bool {
        !name.is_empty() && (self.title == name || self.alias == name)
    }

    /// The rows that can be found by a name of their own.
    pub(in crate::app) fn names(&self) -> Vec<Named> {
        let own = (self.rows.iter())
            .filter(|row| row.is_name)
            .map(|row| Named {
                section: self.title.clone(),
                name: row.words.clone(),
            });
        (own.chain(self.parts.iter().flat_map(Self::names))).collect()
    }

    /// Whether [`matching`](Self::matching) leaves something.
    pub(in crate::app) fn has(
        &self,
        within: &str,
        matches: &mut impl FnMut(&str, &str) -> bool,
    ) -> bool {
        let title = self.path(within);
        matches(within, &self.own_name())
            || (self.rows.iter()).any(|row| !row.words.is_empty() && matches(&title, &row.words))
            || self.parts.iter().any(|part| part.has(&title, matches))
    }

    fn own_name(&self) -> String {
        format!("{} {}", self.title, self.alias)
    }

    fn path(&self, within: &str) -> String {
        format!("{within} {}", self.own_name())
    }

    /// Only the rows that match, or all of them if the section itself does.
    /// `within` is what the section is part of, and `matches` gets that beside a
    /// name.
    pub(in crate::app) fn matching(
        mut self,
        within: &str,
        matches: &mut impl FnMut(&str, &str) -> bool,
    ) -> Option<Self> {
        let title = self.path(within);
        if matches(within, &self.own_name()) {
            return Some(self);
        }
        self.rows
            .retain(|row| !row.words.is_empty() && matches(&title, &row.words));
        self.parts = (self.parts.into_iter())
            .filter_map(|part| part.matching(&title, matches))
            .collect();
        (!self.rows.is_empty() || !self.parts.is_empty()).then_some(self)
    }

    pub(in crate::app) fn view(mut self) -> Div {
        let rows = std::mem::take(&mut self.rows);
        let parts = std::mem::take(&mut self.parts);
        let has_rows = !rows.is_empty();
        let beside = self.beside.take();
        let title = self.title.clone();
        let rows = rows.into_iter().enumerate().map(|(index, row)| {
            column()
                .justify_center()
                .min_h(dp(46.))
                .px_4()
                .py_2()
                .when(index > 0, |line| {
                    line.border_t_1().border_color(DIVIDER.rgb())
                })
                .child(row.view(format!("{title}-{index}").into()))
        });
        let rows = column()
            .rounded_lg()
            .bg(SURFACE.rgb())
            .children(rows.collect::<Vec<_>>());
        let rows = match beside {
            Some(beside) => div().flex().gap_4().child(rows.flex_1()).child(beside),
            None => rows,
        };
        let own = column()
            .gap_2()
            .child(self.heading())
            .when(has_rows, |section| section.child(rows));
        column()
            .gap_4()
            .child(own)
            .children(parts.into_iter().map(Self::view))
    }

    fn heading(self) -> Div {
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

#[cfg(test)]
mod tests {
    use super::SettingsSection;

    fn keys() -> SettingsSection {
        let part = |title: &'static str, names: [&'static str; 2]| {
            names
                .into_iter()
                .fold(SettingsSection::new(title), |part, name| {
                    part.named(name, gpui_kit::Empty)
                })
        };
        SettingsSection::new("Shared with bawa").parts([
            part("Saves", ["Load the save", "Rename"]),
            part("Move", ["Move up", "Move down"]),
        ])
    }

    fn found(query: &str) -> Vec<String> {
        let mut matches = |within: &str, name: &str| {
            let text = format!("{within} {name}").to_lowercase();
            query.split(' ').all(|word| text.contains(word))
        };
        (keys().matching("Saves keys", &mut matches))
            .map(|section| section.names())
            .unwrap_or_default()
            .into_iter()
            .map(|found| format!("{} / {}", found.section, found.name))
            .collect()
    }

    #[test]
    fn a_search_leaves_the_rows_that_match() {
        assert_eq!(found("rename"), ["Saves / Rename"]);
        assert_eq!(found("move down"), ["Move / Move down"]);
        assert!(found("theme").is_empty());
    }

    #[test]
    fn a_search_for_a_section_shows_all_of_it() {
        assert_eq!(found("bawa").len(), 4);
        assert_eq!(found("saves keys").len(), 4);
        assert_eq!(found("move").len(), 2);
    }

    #[test]
    fn rows_without_a_name_come_with_their_section() {
        let section = || SettingsSection::new("Updates").child(gpui_kit::Empty);
        let mut matches = |_: &str, name: &str| name.contains("Mode");
        assert!(section().matching("", &mut matches).is_none());
        let mut matches = |_: &str, name: &str| name.contains("Updates");
        assert!(section().matching("", &mut matches).is_some());
    }

    #[test]
    fn sections_are_known_by_their_title_and_alias() {
        let section = SettingsSection::new("Counting").alias("Hits");
        assert!(section.is_called("Counting") && section.is_called("Hits"));
        assert!(!section.is_called(""));
        assert!(!SettingsSection::new("Counting").is_called(""));
    }
}
