//! Offline archive comparison and extraction.
mod task;
mod tree;
use super::*;
use gpui::component::menu::{DropdownMenu as _, PopupMenuItem};
use std::sync::{Arc, atomic::Ordering::Relaxed};
use task::{Mode, Progress, Selection, Summary};
use veyveytool_unpacker::compare::Cache;
use widgets::{page_header, page_title};

#[derive(Default)]
pub(super) struct Page {
    inputs: Option<[Entity<InputState>; 3]>,
    archives: Vec<String>,
    checked: Option<Selection>,
    summary: Arc<Summary>,
    cache: Cache,
    progress: Option<(Arc<Progress>, Instant)>,
    category: usize,
    dismissed: bool,
    rows: tree::Rows,
    loading: bool,
    last: Option<task::Last>,
    scroll: UniformListScrollHandle,
}

impl Page {
    fn selection(&self, cx: &App) -> Option<Selection> {
        let fields = self.inputs.as_ref()?;
        let [game, output, filter] = fields
            .each_ref()
            .map(|f| f.read(cx).value().trim().to_owned());
        if game.is_empty() || output.is_empty() {
            return None;
        }
        Some(Selection {
            game: game.into(),
            output: output.into(),
            filter,
            archives: self.archives.clone(),
        })
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        if let Some((p, _)) = &self.progress {
            p.cancel.store(true, Relaxed);
        }
    }
}

fn number(n: usize) -> String {
    let mut text = n.to_string();
    for i in (1..text.len()).rev().skip(2).step_by(3) {
        text.insert(i, ',');
    }
    text
}

fn suggested(game: &str) -> String {
    let path = std::path::Path::new(game);
    let name = path
        .file_name()
        .filter(|name| !name.eq_ignore_ascii_case("game"))
        .or_else(|| path.parent()?.file_name())
        .unwrap_or_default();
    dirs::home_dir()
        .unwrap_or_default()
        .join("Unpacked")
        .join(name)
        .display()
        .to_string()
}

fn size(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.2} GiB", bytes as f64 / 1073741824.)
    } else if bytes >= 1 << 20 {
        format!("{:.1} MiB", bytes as f64 / 1048576.)
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.)
    } else {
        format!("{} B", number(bytes as usize))
    }
}

fn bar(fraction: f32) -> Div {
    div().h(dp(3.)).w_full().bg(BORDER.rgb()).child(
        div()
            .h_full()
            .bg(ACCENT.rgb())
            .w(relative(fraction.clamp(0., 1.))),
    )
}

impl Desktop {
    #[cfg(feature = "launch")]
    fn unpack_installs(&self) -> Option<Vec<(String, String)>> {
        use veyveytool_core::launch::LaunchGame;
        Some(
            self.snapshot
                .launch
                .discovery
                .steam
                .games
                .values()
                .filter(|g| g.game != LaunchGame::ArmoredCore6)
                .filter_map(|g| {
                    Some((
                        g.game.label().to_owned(),
                        g.exe_path.parent()?.display().to_string(),
                    ))
                })
                .collect(),
        )
    }

    #[cfg(feature = "launch")]
    fn attached_install(&self) -> Option<String> {
        let game = veyveytool_core::launch::LaunchGame::from_practice_game(self.snapshot.game?)?;
        self.snapshot.connection.as_ref()?;
        self.unpack_installs()?
            .into_iter()
            .find(|(name, _)| name == game.label())
            .map(|(_, path)| path)
    }

    fn scan_unpack(&mut self, mode: Mode, cx: &mut Context<Self>) {
        let page = &mut self.unpack;
        let Some(selection) = page.selection(cx) else {
            return;
        };
        if page.progress.is_some() {
            return;
        }
        let mut cache = std::mem::take(&mut page.cache);
        let progress = Arc::new(Progress::default());
        page.progress = Some((progress.clone(), Instant::now()));
        page.checked = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (cache, result, selection) = cx
                .background_executor()
                .spawn(async move {
                    let result = selection.run(mode, &mut cache, &progress);
                    (cache, result, selection)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let page = &mut this.unpack;
                page.progress = None;
                page.cache = cache;
                page.scroll = UniformListScrollHandle::new();
                let summary = match result {
                    Ok(s) => {
                        page.checked = Some(selection);
                        s
                    }
                    Err(e) => Summary {
                        errors: vec![format!("{e:#}")],
                        ..Default::default()
                    },
                };
                page.category = if (summary.archives.is_empty() && !summary.loose)
                    || (summary.written.is_some() && !summary.errors.is_empty())
                {
                    5
                } else {
                    0
                };
                page.rows = tree::Rows::new(&summary.tree);
                page.dismissed = false;
                page.summary = Arc::new(summary);
                cx.notify();
            });
        })
        .detach();
    }

    fn set_unpack_field(
        &mut self,
        index: usize,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.unpack.progress.is_some() {
            return;
        }
        if let Some(fields) = &self.unpack.inputs {
            if index == 0 {
                let output = suggested(&value);
                fields[1].update(cx, |state, cx| state.set_value(output, window, cx));
                fields[2].update(cx, |state, cx| state.set_value("", window, cx));
            }
            fields[index].update(cx, |state, cx| state.set_value(value, window, cx));
        }
        if index == 0 {
            self.unpack.archives.clear();
        }
        self.scan_unpack(Mode::Look, cx);
        cx.notify();
    }

    fn browse_unpack(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(
                if index == 0 {
                    "Game folder"
                } else {
                    "Output folder"
                }
                .into(),
            ),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = picker.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            this.set_unpack_field(index, path.display().to_string(), window, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    error => this.set_status(format!("Folder picker unavailable: {error:?}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn unpack_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(all(feature = "inspector", not(feature = "launch")))]
        self.ensure_installations(cx);
        if self.unpack.inputs.is_none() {
            if !self.unpack.loading {
                self.unpack.loading = true;
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async { task::previous() })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        this.unpack.last = Some(result.unwrap_or_else(|e| {
                            this.set_status(format!("{e:#}"), true);
                            task::Last::default()
                        }));
                        cx.notify();
                    });
                })
                .detach();
            }
            #[cfg(any(feature = "inspector", feature = "launch"))]
            let Some(installs) = self.unpack_installs() else {
                return muted("Finding games…").p_4().into_any_element();
            };
            let Some(last) = self.unpack.last.take() else {
                return muted("Finding games…").p_4().into_any_element();
            };
            let previous = last.game.display().to_string();
            #[cfg(any(feature = "inspector", feature = "launch"))]
            let game = self
                .attached_install()
                .or_else(|| (!previous.is_empty()).then(|| previous.clone()))
                .or_else(|| installs.first().map(|(_, path)| path.clone()))
                .unwrap_or_default();
            #[cfg(not(any(feature = "inspector", feature = "launch")))]
            let game = previous.clone();
            let output = if game == previous {
                last.output.display().to_string()
            } else {
                suggested(&game)
            };
            self.unpack.inputs = Some(
                [
                    ("Game folder", game),
                    ("Output folder", output),
                    ("Folder or glob, e.g. /chr/*", String::new()),
                ]
                .map(|(placeholder, value)| {
                    let input = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder(placeholder)
                            .default_value(value)
                    });
                    cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| {
                        if matches!(event, InputEvent::Change)
                            && this.unpack.checked.as_ref().is_some_and(|checked| {
                                this.unpack
                                    .selection(cx)
                                    .is_none_or(|current| current.game != checked.game)
                            })
                        {
                            this.unpack.archives.clear();
                        }
                        if matches!(event, InputEvent::PressEnter { .. }) {
                            this.scan_unpack(Mode::Look, cx);
                        }
                        cx.notify();
                    })
                    .detach();
                    input
                }),
            );
            self.scan_unpack(Mode::Look, cx);
        }
        let page = &self.unpack;
        let fields = page.inputs.as_ref().unwrap();
        let selection = page.selection(cx);
        let busy = page.progress.is_some();
        let ready = selection.is_some() && page.checked == selection && !busy;
        let summary = &page.summary;
        let narrow = window.viewport_size().width < dp(1080.);
        let header = self.unpack_header(ready, selection.is_some(), window, cx);
        let mut view = column().size_full().child(header);
        if let Some((p, _)) = &page.progress {
            view = view.child(bar(
                p.done.load(Relaxed) as f32 / p.total.load(Relaxed).max(1) as f32
            ));
        }
        let mut inputs = column().px_4().py_2().gap_2();
        for (index, title) in ["Game", "Output", "Filter"].into_iter().enumerate() {
            let mut line = row()
                .gap_2()
                .child(muted(title).w(dp(62.)))
                .child(Input::new(&fields[index]).small().flex_1().disabled(busy));
            if index < 2 {
                line = line.child(
                    Button::new(format!("unpack-browse-{index}"))
                        .small()
                        .label("Browse")
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.browse_unpack(index, window, cx)
                        })),
                );
            }
            #[cfg(any(feature = "inspector", feature = "launch"))]
            if index == 0 {
                let installs = self.unpack_installs().unwrap_or_default();
                if !installs.is_empty() {
                    line = line.child(self.unpack_choices("Installed", 0, installs, cx));
                }
            }
            if index == 1
                && ready
                && let Some(free) = summary.free
            {
                line = line.child(if free < summary.added {
                    label(format!("Not enough space · {} free", size(free))).text_color(BAD.rgb())
                } else {
                    muted(format!("{} free", size(free)))
                });
            }
            if index == 2 && !fields[2].read(cx).value().is_empty() {
                line = line.child(
                    Button::new("unpack-clear")
                        .small()
                        .label("Clear")
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.set_unpack_field(2, String::new(), window, cx)
                        })),
                );
            }
            inputs = inputs.child(line);
        }
        view = view.child(inputs);
        if !busy && page.checked.is_some() && !ready {
            return view
                .child(muted("Selection changed").p_4())
                .into_any_element();
        }
        if summary.archives.is_empty() && !summary.loose && summary.errors.is_empty() {
            return view
                .child(muted("No archives scanned").p_4())
                .into_any_element();
        }
        if ready && summary.updated && !page.dismissed {
            let count = summary.changed.len();
            let message = if count == 0 {
                "Game updated · No unpacked files changed"
            } else {
                "Game archives changed"
            };
            view = view.child(
                row()
                    .px_4()
                    .gap_2()
                    .child(label(message).text_color(if count == 0 {
                        GOOD.rgb()
                    } else {
                        WARNING.rgb()
                    }))
                    .when(count > 0, |row| {
                        row.child(
                            Button::new("show-changed")
                                .small()
                                .label(format!("What changed ({})", number(count)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.unpack.category = 6;
                                    this.unpack.scroll = UniformListScrollHandle::new();
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        Button::new("dismiss-update")
                            .small()
                            .ghost()
                            .label("Dismiss")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.unpack.dismissed = true;
                                cx.notify();
                            })),
                    ),
            );
        }
        if summary.loose {
            return view
                .child(
                    row()
                        .items_stretch()
                        .flex_1()
                        .min_h_0()
                        .py_2()
                        .pl_4()
                        .child(self.unpack_list(cx)),
                )
                .into_any_element();
        }
        let mut archives = column()
            .w(dp(if narrow { 190. } else { 282. }))
            .px_4()
            .gap_2()
            .child(
                Button::new("unpack-all")
                    .small()
                    .label("All archives")
                    .selected(page.archives.is_empty())
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.unpack.archives.clear();
                        this.scan_unpack(Mode::Look, cx);
                    })),
            );
        for a in &summary.archives {
            let name = a.name.clone();
            let selected = page.archives.is_empty() || page.archives.contains(&name);
            let mut item = column()
                .flex_shrink_0()
                .gap_1()
                .py_1()
                .id(SharedString::from(format!("unpack-{name}")))
                .cursor_pointer()
                .child(
                    row()
                        .gap_2()
                        .child(
                            label(name.clone())
                                .flex_1()
                                .when(selected, |x| x.text_color(ACCENT.rgb())),
                        )
                        .when(selected, |line| line.child(muted(size(a.size)))),
                );
            if selected {
                item = item
                    .child(bar(a.same as f32 / a.count.max(1) as f32))
                    .child(muted(format!(
                        "{} / {} same",
                        number(a.same),
                        number(a.count)
                    )))
                    .when(a.missing > 0 || a.different > 0, |item| {
                        let counts = match (a.missing, a.different) {
                            (0, n) => format!("{} different", number(n)),
                            (n, 0) => format!("{} missing", number(n)),
                            (m, d) => format!("{} missing · {} different", number(m), number(d)),
                        };
                        item.child(muted(counts))
                    });
            }
            archives = archives.child(item.on_click(cx.listener(move |this, _, _, cx| {
                if this.unpack.progress.is_some() {
                    return;
                }
                let selected = &mut this.unpack.archives;
                if selected.contains(&name) {
                    selected.retain(|n| n != &name);
                } else {
                    selected.push(name.clone());
                }
                this.scan_unpack(Mode::Look, cx);
            })));
        }
        view.child(
            row()
                .items_stretch()
                .flex_1()
                .min_h_0()
                .py_2()
                .child(archives.overflow_y_scrollbar())
                .child(self.unpack_list(cx)),
        )
        .into_any_element()
    }

    fn unpack_header(
        &self,
        ready: bool,
        can_scan: bool,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let page = &self.unpack;
        let summary = &page.summary;
        let mut header = page_header()
            .child(
                page_title(if ready { summary.game } else { "Unpack" })
                    .flex_shrink(1.)
                    .truncate(),
            )
            .child(div().flex_1());
        if let Some((p, start)) = &page.progress {
            window.request_animation_frame();
            let paused = p.paused.load(Relaxed);
            let done = p.done.load(Relaxed);
            let total = p.total.load(Relaxed);
            let counts = format!("{} / {}", number(done), number(total));
            let mut status = format!("Checking · {counts}");
            if paused {
                status = format!("Paused · {counts}");
            } else if let Some(at) = p.writing.get() {
                let bytes = p.bytes.load(Relaxed);
                let rate = (bytes as f64 / at.elapsed().as_secs_f64().max(0.01)) as u64;
                status = format!("Writing · {counts} · {}/s", size(rate));
                if let Some(seconds) = p.size.load(Relaxed).saturating_sub(bytes).checked_div(rate)
                {
                    status.push_str(&format!(" · {} s left", number(seconds as usize)));
                }
            } else if total == 0 {
                status = format!("Opening archives · {} s", start.elapsed().as_secs());
            }
            let pause = p.clone();
            let cancel = p.clone();
            header = header
                .child(label(status))
                .child(
                    Button::new("unpack-pause")
                        .label(if paused { "Resume" } else { "Pause" })
                        .small()
                        .on_click(move |_, _, _| {
                            pause.paused.fetch_xor(true, Relaxed);
                        }),
                )
                .child(
                    Button::new("unpack-cancel")
                        .label("Cancel")
                        .small()
                        .on_click(move |_, _, _| cancel.cancel.store(true, Relaxed)),
                );
        } else if ready && summary.loose {
            let all = &summary.tree.0[0];
            header = header
                .child(muted(format!(
                    "{} {} · {}",
                    number(all.count),
                    if all.count == 1 { "file" } else { "files" },
                    size(all.bytes)
                )))
                .child(
                    Button::new("unpack-scan")
                        .small()
                        .label("Scan")
                        .disabled(!can_scan)
                        .on_click(cx.listener(|this, _, _, cx| this.scan_unpack(Mode::Scan, cx))),
                );
        } else {
            let pending = summary.missing.len() + summary.different.len();
            let action = if !ready {
                "Scan and unpack".to_owned()
            } else if summary.tree.0[0].count == 0 {
                "No matches".to_owned()
            } else if pending == 0 {
                "Up to date".to_owned()
            } else {
                format!(
                    "Unpack {} {} · {}",
                    number(pending),
                    if pending == 1 { "file" } else { "files" },
                    size(summary.bytes)
                )
            };
            if ready && let Some(n) = summary.written {
                header = header.child(muted(format!("{} written", number(n))));
            }
            let desktop = cx.entity();
            let all = &summary.tree.0[0];
            let rewrite = format!(
                "Rewrite all {} files · {}",
                number(all.count),
                size(all.bytes)
            );
            header = header
                .child(
                    Button::new("unpack-scan")
                        .small()
                        .label("Scan")
                        .disabled(!can_scan)
                        .on_click(cx.listener(|this, _, _, cx| this.scan_unpack(Mode::Scan, cx))),
                )
                .child(
                    Button::new("unpack-update")
                        .small()
                        .primary()
                        .label(action)
                        .disabled(
                            !can_scan
                                || (ready
                                    && (pending == 0
                                        || summary.free.is_some_and(|free| free < summary.added))),
                        )
                        .tooltip(
                            "Restore missing files and replace files that differ from the game",
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.scan_unpack(Mode::Update, cx))),
                )
                .child(
                    Button::new("unpack-more")
                        .small()
                        .icon(icon("more"))
                        .disabled(
                            !ready
                                || all.count == 0
                                || summary.free.is_some_and(|free| free < summary.added),
                        )
                        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                            let desktop = desktop.clone();
                            menu.item(PopupMenuItem::new(rewrite.clone()).on_click(
                                move |_, _, cx| {
                                    desktop
                                        .update(cx, |this, cx| this.scan_unpack(Mode::Rewrite, cx));
                                },
                            ))
                        }),
                );
        }
        header
    }

    #[cfg(any(feature = "inspector", feature = "launch"))]
    fn unpack_choices(
        &self,
        title: &'static str,
        index: usize,
        choices: Vec<(String, String)>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let desktop = cx.entity();
        Button::new(title)
            .small()
            .label(title)
            .disabled(self.unpack.progress.is_some())
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                for (name, value) in &choices {
                    let desktop = desktop.clone();
                    let value = value.clone();
                    menu = menu.item(PopupMenuItem::new(name.clone()).on_click(
                        move |_, window, cx| {
                            desktop.update(cx, |this, cx| {
                                this.set_unpack_field(index, value.clone(), window, cx)
                            });
                        },
                    ));
                }
                menu
            })
    }

    fn unpack_list(&self, cx: &Context<Self>) -> Div {
        let page = &self.unpack;
        let s = &page.summary;
        let category = page.category;
        let counts = [
            page.rows.len,
            s.missing.len(),
            s.different.len(),
            s.extra.len(),
            s.unknown.len(),
            s.errors.len(),
            s.changed.len(),
        ];
        let mut tabs = row().gap_1().flex_wrap();
        for (index, title) in [
            "Folders",
            "Missing",
            "Different",
            "Extra",
            "Unknown",
            "Errors",
        ]
        .into_iter()
        .enumerate()
        {
            if index > 0 && counts[index] == 0 {
                continue;
            }
            tabs = tabs.child(
                Button::new(format!("unpack-tab-{index}"))
                    .small()
                    .ghost()
                    .label(if index == 0 {
                        title.to_owned()
                    } else {
                        format!("{title} {}", number(counts[index]))
                    })
                    .selected(index == category)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.unpack.category = index;
                        this.unpack.scroll = UniformListScrollHandle::new();
                        cx.notify();
                    })),
            );
        }
        let count = counts[category];
        let mut view = column().flex_1().pr_4().gap_2().child(tabs);
        if count == 0 {
            return view.child(muted(if category == 6 {
                "No changes"
            } else {
                "No matching files"
            }));
        }
        let scroll = page.scroll.clone();
        let list = uniform_list(
            "unpack-files",
            count,
            cx.processor(
                move |this,
                      range: std::ops::Range<usize>,
                      window: &mut Window,
                      cx: &mut Context<Self>| {
                    range.map(|i| this.unpack_line(i, window, cx)).collect()
                },
            ),
        )
        .track_scroll(&scroll)
        .size_full();
        view = view.child(
            div()
                .flex_1()
                .min_h_0()
                .relative()
                .child(list)
                .vertical_scrollbar(&scroll),
        );
        view
    }

    fn unpack_action(
        &self,
        index: usize,
        path: String,
        pending: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let focus = window
            .use_keyed_state(("unpack-focus", index), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let selected = self
            .unpack
            .inputs
            .as_ref()
            .is_some_and(|fields| fields[2].read(cx).value().as_ref() == path);
        div()
            .when(!selected && !focus.is_focused(window), |d| {
                d.opacity(0.).group_hover("unpack-row", |s| s.opacity(1.))
            })
            .child(
                Button::new(("unpack-one", index))
                    .track_focus(&focus)
                    .small()
                    .ghost()
                    .label("Unpack")
                    .disabled(
                        !pending
                            || self.unpack.progress.is_some()
                            || path.contains([',', '*', '?']),
                    )
                    .tooltip(format!("Unpack {path}"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.unpack.progress.is_none()
                            && let Some(fields) = &this.unpack.inputs
                        {
                            fields[2]
                                .update(cx, |field, cx| field.set_value(path.clone(), window, cx));
                            this.scan_unpack(Mode::Update, cx);
                        }
                    })),
            )
    }

    fn unpack_line(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let page = &self.unpack;
        let s = &page.summary;
        let line = row().w_full().gap_2().h(dp(36.)).pr_2();
        if page.category != 0 {
            let text = match page.category {
                1 => s.missing[index].display().to_string(),
                2 => s.different[index].display().to_string(),
                3 => s.extra[index].display().to_string(),
                4 => s.unknown[index].display().to_string(),
                5 => s.errors[index].clone(),
                _ => s.changed[index].display().to_string(),
            };
            return line.child(label(text).truncate()).into_any_element();
        }
        let line = line.group("unpack-row");
        match page.rows.at(index) {
            tree::Line::Folder(id) => {
                let folder = &s.tree.0[id];
                let depth = folder.path.matches('/').count() - 1;
                let path = format!("/{}", folder.path);
                let name = folder
                    .path
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                let mut stats = if folder.count == 1 {
                    "1 file".to_owned()
                } else {
                    number(folder.count) + " files"
                };
                if folder.missing > 0 {
                    stats.push_str(&format!(" · {} missing", number(folder.missing)));
                }
                if folder.different > 0 {
                    stats.push_str(&format!(" · {} different", number(folder.different)));
                }
                line.pl(dp(depth as f32 * 14.))
                    .child(
                        row()
                            .id(("folder", id))
                            .gap_2()
                            .cursor_pointer()
                            .flex_1()
                            .h_full()
                            .hover(|style| style.bg(HOVER.rgb()))
                            .child(icon(if page.rows.expanded(id) {
                                "expand"
                            } else {
                                "chevron"
                            }))
                            .child(label(name).truncate().flex_1())
                            .child(muted(stats).truncate())
                            .child(muted(size(folder.bytes)).w(dp(88.)).text_right())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let page = &mut this.unpack;
                                page.rows.toggle(&page.summary.tree, id);
                                cx.notify();
                            })),
                    )
                    .when(!s.loose, |line| {
                        line.child(self.unpack_action(
                            index,
                            path,
                            folder.missing + folder.different > 0,
                            window,
                            cx,
                        ))
                    })
                    .into_any_element()
            }
            tree::Line::File(id, offset) => {
                use veyveytool_unpacker::compare::State;
                let folder = &s.tree.0[id];
                let (path, state, bytes) = &folder.files[offset];
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                line.pl(dp(folder.path.matches('/').count() as f32 * 14.))
                    .child(div().w(dp(18.)).flex_shrink_0())
                    .child(label(name).truncate().flex_1())
                    .when(!s.loose, |line| {
                        line.child(match state {
                            State::Same => muted("Same"),
                            State::Missing => muted("Missing"),
                            State::Different => label("Different").text_color(WARNING.rgb()),
                        })
                    })
                    .child(muted(size(*bytes)).w(dp(88.)).text_right())
                    .when(!s.loose, |line| {
                        line.child(self.unpack_action(
                            index,
                            format!("/{}", path.to_string_lossy().replace('\\', "/")),
                            *state != State::Same,
                            window,
                            cx,
                        ))
                    })
                    .into_any_element()
            }
        }
    }
}
