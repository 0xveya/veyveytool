//! Mods picker, per-mod switches, drag-to-reorder priority list, clash summary,
//! isolated save toggle, and pre-launch mod warnings inside the compact launch
//! popover.

use super::{InlinePicker, LaunchAction};
use crate::app::*;
use gpui::component::{switch::Switch, tooltip::Tooltip};
use veyveytool_core::{
    launch::LaunchGame,
    mods::{CheckKind, FileClash, ModEntry, ModSet, SetKind, default_isolated_save_name},
};

#[derive(Clone, Debug)]
struct DraggedModEntry {
    set_id: String,
    index: usize,
    name: String,
}

impl Render for DraggedModEntry {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        row()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(SURFACE.rgb())
            .border_1()
            .border_color(ACCENT.rgb())
            .shadow_md()
            .child(label(self.name.clone()).text_size(dp(12.)))
    }
}

fn mod_tooltip(text: String) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}

fn shorten_home(path: &std::path::Path) -> String {
    if let Some(home) = dirs::home_dir()
        && let Ok(rel) = path.strip_prefix(&home)
    {
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}

fn clashes_tooltip(clashes: &[FileClash]) -> String {
    let mut lines: Vec<String> = clashes
        .iter()
        .take(8)
        .map(|c| {
            format!(
                "{}: {}, not {}",
                c.relative_path,
                c.winner_name,
                c.losers.join(", ")
            )
        })
        .collect();
    if clashes.len() > 8 {
        lines.push(format!("…and {} more", clashes.len() - 8));
    }
    lines.push("The upper mod wins, drag to change the order".into());
    lines.join("\n")
}

impl Desktop {
    pub(super) fn popover_mods_section(&self, game: LaunchGame, cx: &Context<Self>) -> Div {
        let mods_snap = &self.snapshot.launch.mods;
        let active_set = mods_snap.config.active_for(game);
        let saved_sets = mods_snap.config.sets_for(game);
        let suggestions = mods_snap
            .suggestions
            .get(&game)
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        let current_label = active_set
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "None".into());
        let open = self.game_launch.inline_picker == Some(InlinePicker::Mods);

        let trigger = self
            .button(
                "pop-mods-trigger",
                current_label,
                Action::Launch(LaunchAction::ToggleInlinePicker(InlinePicker::Mods)),
                true,
                cx,
            )
            .small()
            .dropdown_caret(true)
            .tooltip("Select mods or drop a folder / .zip onto the window");

        let mut col = column().gap_1p5().child(
            row()
                .gap_2()
                .child(label("Mods").text_size(dp(13.)).flex_1())
                .child(trigger),
        );

        if open {
            col = col.child(self.popover_mods_dropdown(
                game,
                active_set,
                &saved_sets,
                suggestions,
                cx,
            ));
        }

        if let Some(err) = &mods_snap.last_error {
            col = col.child(
                row()
                    .gap_1p5()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(BAD.alpha(0x1c))
                    .border_1()
                    .border_color(BAD.alpha(0x66))
                    .child(
                        label(err.clone())
                            .text_size(dp(11.))
                            .text_color(BAD.rgb())
                            .flex_1(),
                    )
                    .child(
                        self.icon_button(
                            "pop-mods-clear-err",
                            "close",
                            "Dismiss",
                            Action::Launch(LaunchAction::ClearModError),
                            true,
                            cx,
                        )
                        .xsmall(),
                    ),
            );
        }

        #[cfg(feature = "unpacker")]
        if let Ok(store) = veyveytool_core::textures::store(game)
            && let Ok(library) = store.load()
            && !library.items.is_empty()
        {
            let count = library.items.iter().filter(|item| item.enabled).count();
            let available = veyveytool_core::mods::support(game)
                == veyveytool_core::mods::Support::Full
                && active_set.is_none_or(|s| s.kind == SetKind::Managed);
            let mut line = row()
                .gap_2()
                .child(
                    label("My textures")
                        .id("launch-my-textures")
                        .text_size(dp(13.))
                        .cursor_pointer()
                        .hover(|s| s.text_color(ACCENT.rgb()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_game_textures(game, window, cx)
                        })),
                )
                .child(div().flex_1());
            if available {
                let disabled = library.disabled;
                line = line.child(muted(count.to_string())).child(
                    Switch::new("launch-textures")
                        .xsmall()
                        .checked(!disabled)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Err(e) = store.set_disabled(!disabled) {
                                this.set_status(format!("{e:#}"), true);
                            }
                            cx.notify();
                        })),
                );
            } else {
                line = line.child(muted("Export only"));
            }
            col = col.child(line);
        }
        if let Some(notice) = &mods_snap.notice {
            col = col.child(muted(notice.clone()).text_size(dp(11.)));
        }

        if let Some(set) = active_set {
            col = col.child(self.popover_active_mod_details(set, cx));
        }

        col
    }

    fn popover_mods_dropdown(
        &self,
        game: LaunchGame,
        active_set: Option<&ModSet>,
        saved_sets: &[&ModSet],
        suggestions: &[veyveytool_core::mods::ModSuggestion],
        cx: &Context<Self>,
    ) -> Div {
        let mut list = column()
            .p_1()
            .gap_0p5()
            .rounded_md()
            .bg(BG.rgb())
            .border_1()
            .border_color(BORDER.rgb());

        list = list.child(self.popover_choice_line(
            "pop-mods-none".into(),
            "None".into(),
            active_set.is_none(),
            Action::Launch(LaunchAction::SelectModSet(game, None)),
            cx,
        ));

        for set in saved_sets {
            let is_active = active_set.is_some_and(|a| a.id == set.id);
            let set_id = set.id.clone();
            let remove_id = set.id.clone();
            let tip = if set.summary.is_empty() {
                shorten_home(&set.root_dir)
            } else {
                format!("{} · {}", set.summary, shorten_home(&set.root_dir))
            };
            list = list.child(
                row()
                    .id(SharedString::from(format!("pop-mod-set-{}", set.id)))
                    .gap_1()
                    .items_center()
                    .tooltip(mod_tooltip(tip))
                    .child(div().flex_1().min_w_0().child(self.popover_choice_line(
                        format!("pop-mod-pick-{}", set.id).into(),
                        set.name.clone(),
                        is_active,
                        Action::Launch(LaunchAction::SelectModSet(game, Some(set_id))),
                        cx,
                    )))
                    .child(
                        self.icon_button(
                            SharedString::from(format!("pop-mod-rm-{}", set.id)),
                            "close",
                            "Remove from list (keeps files)",
                            Action::Launch(LaunchAction::RemoveModSet(remove_id)),
                            true,
                            cx,
                        )
                        .xsmall(),
                    ),
            );
        }

        if !suggestions.is_empty() {
            list = list.child(div().my_0p5().h(px(1.)).bg(BORDER.rgb()));
            for (idx, s) in suggestions.iter().take(6).enumerate() {
                let path = s.path.clone();
                let tip = format!("{} · {}", s.summary, shorten_home(&s.path));
                list = list.child(
                    row()
                        .id(SharedString::from(format!("pop-mod-sug-{idx}")))
                        .px_2()
                        .py_1()
                        .gap_1p5()
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(|st| st.bg(HOVER.rgb()))
                        .tooltip(mod_tooltip(tip))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.action(
                                Action::Launch(LaunchAction::AddModPath(game, path.clone())),
                                window,
                                cx,
                            );
                        }))
                        .child(icon("folder").size(dp(12.)).text_color(MUTED.rgb()))
                        .child(label(s.name.clone()).text_size(dp(12.)).flex_1().truncate())
                        .child(muted(s.source).text_size(dp(10.))),
                );
            }
        }

        list = list.child(div().my_0p5().h(px(1.)).bg(BORDER.rgb()));
        list = list.child(
            row()
                .gap_1()
                .child(
                    self.button(
                        "pop-mods-choose-dir",
                        "Choose folder…",
                        Action::Launch(LaunchAction::PickModFolder(game)),
                        true,
                        cx,
                    )
                    .ghost()
                    .xsmall()
                    .icon(icon("folder").size(dp(12.)))
                    .flex_1(),
                )
                .child(
                    self.button(
                        "pop-mods-choose-file",
                        ".zip / file…",
                        Action::Launch(LaunchAction::PickModFile(game)),
                        true,
                        cx,
                    )
                    .ghost()
                    .xsmall()
                    .tooltip("Choose a .zip archive, .me3 profile, modengine.toml, or DLL"),
                ),
        );
        list
    }

    fn popover_active_mod_details(&self, set: &ModSet, cx: &Context<Self>) -> Div {
        let mut details = column().gap_1p5();

        if !set.summary.is_empty() {
            details = details.child(
                div()
                    .id("pop-mods-summary")
                    .tooltip(mod_tooltip(shorten_home(&set.root_dir)))
                    .child(muted(set.summary.clone()).text_size(dp(11.)).truncate()),
            );
        }

        let report = self.snapshot.launch.mods.reports.get(&set.game);
        let (checks, clashes) = match report {
            Some(report) => (report.checks.as_slice(), report.clashes.as_slice()),
            None => Default::default(),
        };
        if set.entries.len() > 1 {
            let mut entries_col = column()
                .p_1()
                .gap_0p5()
                .rounded_md()
                .bg(BG.rgb())
                .border_1()
                .border_color(BORDER.rgb());
            let total = set.entries.len();
            for (idx, entry) in set.entries.iter().enumerate() {
                entries_col =
                    entries_col.child(self.popover_mod_entry_row(set, entry, idx, total, cx));
            }
            details = details.child(entries_col);
        }

        if !clashes.is_empty() {
            let text = if clashes.len() == 1 {
                "1 file clash".into()
            } else {
                format!("{} file clashes", clashes.len())
            };
            details = details.child(
                row()
                    .id("pop-mods-clashes")
                    .gap_1p5()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(WARNING.alpha(0x1a))
                    .tooltip(mod_tooltip(clashes_tooltip(clashes)))
                    .child(icon("warning").size(dp(12.)).text_color(WARNING.rgb()))
                    .child(label(text).text_size(dp(11.)).text_color(WARNING.rgb())),
            );
        }

        if set.kind == SetKind::Managed {
            let isolated = set.isolated_save.is_some();
            let save_name = set
                .isolated_save
                .clone()
                .unwrap_or_else(|| default_isolated_save_name(&set.name));
            let set_id = set.id.clone();
            details = details.child(
                row()
                    .id("pop-mods-save-row")
                    .gap_2()
                    .tooltip(mod_tooltip(format!(
                        "Uses {save_name} so your normal save stays untouched"
                    )))
                    .child(label("Own save file").text_size(dp(12.)).flex_1())
                    .child(
                        self.setting_switch(
                            "pop-mods-isolated-save",
                            "Own save file",
                            isolated,
                            Action::Launch(LaunchAction::SetModIsolatedSave(set_id, !isolated)),
                            cx,
                        )
                        .small(),
                    ),
            );
        }

        for (i, chk) in checks.iter().enumerate() {
            let color = match chk.kind {
                CheckKind::SeamlessCoopNotice => MUTED.rgb(),
                _ if !chk.can_continue => BAD.rgb(),
                _ => WARNING.rgb(),
            };
            let bg = match chk.kind {
                CheckKind::SeamlessCoopNotice => BG.rgb(),
                _ if !chk.can_continue => BAD.alpha(0x18),
                _ => WARNING.alpha(0x18),
            };
            details = details.child(
                div()
                    .id(SharedString::from(format!("pop-mod-chk-{i}")))
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(bg)
                    .child(
                        label(chk.message.clone())
                            .text_size(dp(11.))
                            .text_color(color),
                    ),
            );
        }

        details
    }

    fn popover_mod_entry_row(
        &self,
        set: &ModSet,
        entry: &ModEntry,
        index: usize,
        total: usize,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let set_id = set.id.clone();
        let entry_id = entry.id.clone();
        let drag_payload = DraggedModEntry {
            set_id: set.id.clone(),
            index,
            name: entry.name.clone(),
        };
        let drop_set = set.id.clone();
        let tip = format!(
            "{}\nDrag to reorder, the upper mod wins",
            shorten_home(entry.kind.path())
        );

        let up_set = set.id.clone();
        let down_set = set.id.clone();

        row()
            .id(SharedString::from(format!("pop-mod-entry-{index}")))
            .px_1p5()
            .py_0p5()
            .gap_1p5()
            .rounded_sm()
            .items_center()
            .hover(|s| s.bg(HOVER.rgb()))
            .tooltip(mod_tooltip(tip))
            .on_drag(drag_payload, |dragged, _, _, cx| {
                cx.new(|_| dragged.clone())
            })
            .drag_over::<DraggedModEntry>(|s, _, _, _| s.border_t_2().border_color(ACCENT.rgb()))
            .on_drop(
                cx.listener(move |this, dragged: &DraggedModEntry, window, cx| {
                    if dragged.set_id == drop_set && dragged.index != index {
                        this.action(
                            Action::Launch(LaunchAction::ReorderModEntry(
                                drop_set.clone(),
                                dragged.index,
                                index,
                            )),
                            window,
                            cx,
                        );
                    }
                }),
            )
            .child(icon("grip").size(dp(11.)).text_color(MUTED.rgb()))
            .child(
                Switch::new(SharedString::from(format!("pop-mod-sw-{index}")))
                    .xsmall()
                    .checked(entry.enabled)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action(
                            Action::Launch(LaunchAction::ToggleModEntry(
                                set_id.clone(),
                                entry_id.clone(),
                            )),
                            window,
                            cx,
                        );
                    })),
            )
            .child(
                label(entry.name.clone())
                    .text_size(dp(12.))
                    .flex_1()
                    .truncate()
                    .when(!entry.enabled, |l| l.text_color(MUTED.rgb())),
            )
            .when(index > 0, |r| {
                r.child(
                    self.icon_button(
                        SharedString::from(format!("pop-mod-up-{index}")),
                        "arrow-up",
                        "Move up (higher priority)",
                        Action::Launch(LaunchAction::ReorderModEntry(up_set, index, index - 1)),
                        true,
                        cx,
                    )
                    .xsmall(),
                )
            })
            .when(index + 1 < total, |r| {
                r.child(
                    self.icon_button(
                        SharedString::from(format!("pop-mod-dn-{index}")),
                        "arrow-down",
                        "Move down (lower priority)",
                        Action::Launch(LaunchAction::ReorderModEntry(down_set, index, index + 1)),
                        true,
                        cx,
                    )
                    .xsmall(),
                )
            })
    }
}
