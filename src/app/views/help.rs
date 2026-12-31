use super::*;

impl Desktop {
    pub(super) fn shortcut_groups(&self) -> Vec<(&'static str, Vec<(String, String)>)> {
        let mut groups: Vec<_> = [
            (
                "Navigation",
                vec![
                    ("Command palette", "Ctrl+K"),
                    ("Collapse / expand sidebar", "Ctrl+B"),
                    ("Back / forward", "Ctrl+O / Ctrl+I"),
                    ("Search jump history", "Ctrl+Shift+K"),
                    ("Find a note", "Ctrl+Shift+N"),
                    ("Search in every note", "Ctrl+Shift+F"),
                    ("Search a list instead of opening it", "Shift+click"),
                    ("Half a page down / up in a list", "Ctrl+D / Ctrl+U"),
                    ("Return from Settings", "Esc"),
                    ("Theme picker", "F12"),
                    ("Larger / smaller / normal size", "Ctrl++ / Ctrl+- / Ctrl+0"),
                ],
            ),
            (
                "Practice",
                vec![
                    ("Find in feature or settings", "Ctrl+F or /"),
                    ("Practice pages", "Ctrl+1–9"),
                    ("Practice tabs", "Alt+Shift+1–9"),
                    ("Previous / next section", "Ctrl+PgUp / PgDn"),
                    ("Feature tabs", "Ctrl+Tab"),
                    ("Next / previous pane", "Ctrl+J / Ctrl+Shift+J"),
                    ("Pop out / dock pane", "Ctrl+Shift+O"),
                    ("Fullscreen pane (under the pointer)", "Ctrl+Space"),
                    ("Cancel dragging", "Esc"),
                    ("Undo / redo while editing a page", "Ctrl+Z / Ctrl+Shift+Z"),
                    ("Move / hide a control of it", "Alt+arrows / Del"),
                    ("Help", "F1"),
                ],
            ),
        ]
        .into_iter()
        .map(|(heading, shortcuts)| {
            (
                heading,
                shortcuts
                    .into_iter()
                    .map(|(label, shortcut)| (label.to_owned(), shortcut.to_owned()))
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
        for tab in Tab::ALL {
            if let Some(shortcut) = self.ui.bindings.for_tab(tab) {
                groups[0].1.push((tab.label().into(), shortcut.to_string()));
            }
        }
        #[cfg(feature = "lua")]
        {
            let own = self.lua_shortcuts();
            if !own.is_empty() {
                groups.insert(0, (lua::NAME, own));
            }
        }
        groups
    }

    pub(super) fn help_view(&self, window: &Window) -> AnyElement {
        let wide = scale::units(window.viewport_size().width) >= 1000.;
        let mut columns = div()
            .flex()
            .w_full()
            .max_w(dp(1800.))
            .gap_4()
            .p_4()
            .when(!wide, |style| style.flex_col());
        // Plain sections, no card outlines.
        for (heading, shortcuts) in self.shortcut_groups() {
            let mut group = column()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(card_title(heading).pb_1());
            for (description, shortcut) in shortcuts {
                group = group.child(
                    row()
                        .min_h(dp(28.))
                        .gap_4()
                        .child(label(description).flex_1())
                        .child(kbd(shortcut)),
                );
            }
            columns = columns.child(group);
        }
        div()
            .id("help-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(columns)
            .into_any_element()
    }

    pub(super) fn diagnostics_view(&self) -> AnyElement {
        let line = |name: &str, value: String| {
            row()
                .min_h(dp(28.))
                .gap_4()
                .child(muted(name.to_owned()).w(dp(140.)).flex_shrink_0())
                .child(label(value))
        };
        let mut process = column().gap_1().child(card_title("Process").pb_1());
        if self.snapshot.connection.is_some() {
            for (name, value) in &self.snapshot.diagnostics {
                process = process.child(line(name, value.clone()));
            }
        } else {
            process = process.child(muted("Not attached"));
        }
        let build = super::super::updates::provenance();
        let mut build_col = column()
            .gap_1()
            .child(card_title("Build").pb_1())
            .child(line("Version", env!("CARGO_PKG_VERSION").to_owned()));
        if !build.commit.is_empty() {
            build_col = build_col.child(line(
                "Commit",
                if build.dirty {
                    format!("{} · with local changes", build.short())
                } else {
                    build.short().to_owned()
                },
            ));
        }
        if !build.branch.is_empty() {
            build_col = build_col.child(line("Branch", build.branch.clone()));
        }
        if !build.remote.is_empty() {
            build_col = build_col.child(line("Remote", build.remote.clone()));
        }
        column()
            .flex_1()
            .min_h_0()
            .max_w(dp(720.))
            .gap_6()
            .px_3()
            .pt_1()
            .child(process)
            .child(build_col)
            .into_any_element()
    }
}
