//! Tree rows, archive sidebar, and texture/capabilities preview for the Unpack tab.
use super::task::{PreviewData, TakeOutTarget};
use super::tree::{ContainerKey, ContainerState, Row};
use super::*;
use gpui::RenderImage;

impl Desktop {
    pub(super) fn unpack_archives_sidebar(&self, narrow: bool, cx: &Context<Self>) -> Div {
        let page = &self.unpack;
        let summary = &page.summary;
        let busy = page.progress.is_some();
        let mut archives = column()
            .w(dp(if narrow { 184. } else { 256. }))
            .flex_shrink_0()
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
        archives
    }

    pub(super) fn unpack_list(&self, cx: &Context<Self>) -> Div {
        let page = &self.unpack;
        let s = &page.summary;
        let category = page.category;
        let counts = [
            page.rows.len(),
            s.missing.len(),
            s.different.len(),
            s.extra.len(),
            s.unknown.len(),
            s.errors.len(),
            s.changed.len(),
        ];
        let mut tabs = row().gap_1().flex_wrap().items_center();
        for (index, title) in [
            "Files",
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
        if category == 0 && !page.ticked.is_empty() {
            tabs = tabs.child(div().flex_1()).child(
                Button::new("unpack-clear-ticks")
                    .xsmall()
                    .ghost()
                    .label(format!("Clear {} selected", number(page.ticked.len())))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.unpack.ticked.clear();
                        this.unpack.refresh_plan();
                        cx.notify();
                    })),
            );
        }
        let count = counts[category];
        let alone = category == 0 && page.ticked.is_empty() && counts[1..6] == [0; 5];
        let view = column()
            .flex_1()
            .min_w_0()
            .pr_4()
            .gap_2()
            .when(!alone, |view| view.child(tabs));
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
        view.child(
            div()
                .flex_1()
                .min_h_0()
                .relative()
                .child(list)
                .vertical_scrollbar(&scroll),
        )
    }

    fn unpack_line(
        &self,
        index: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = &self.unpack;
        let s = &page.summary;
        let line = row().w_full().gap_2().h(dp(34.)).pr_2().items_center();
        if page.category != 0 {
            let text = match page.category {
                1 => s.missing[index].display().to_string(),
                2 => s.different[index].display().to_string(),
                3 => s.extra[index].display().to_string(),
                4 => s.unknown[index].display().to_string(),
                5 => s.errors[index].clone(),
                _ => s.changed[index].display().to_string(),
            };
            return line
                .child(
                    label(text)
                        .truncate()
                        .when(page.category == 5, |l| l.text_color(BAD.rgb())),
                )
                .into_any_element();
        }
        let focused = page.cursor == Some(index);
        let line = line
            .group("unpack-row")
            .when(focused, |l| l.bg(HOVER.rgb()));
        match &page.rows.rows[index] {
            Row::Folder {
                id,
                depth,
                matched_count,
                matched_bytes,
                expanded,
            } => {
                let matched = (*matched_count, *matched_bytes);
                self.unpack_folder_row(line, index, (*id, *expanded), *depth, matched, cx)
            }
            Row::File {
                folder_id,
                offset,
                depth,
            } => self.unpack_file_row(line, index, *folder_id, *offset, *depth, cx),
            Row::Entry {
                parent,
                index: entry_idx,
                depth,
            } => self.unpack_entry_row(line, index, parent, *entry_idx, *depth, cx),
            Row::ContainerNote { depth, text, error } => line
                .pl(dp(*depth as f32 * 16. + 26.))
                .child(
                    label(text.clone())
                        .text_size(dp(12.))
                        .text_color(if *error { BAD.rgb() } else { MUTED.rgb() })
                        .truncate(),
                )
                .into_any_element(),
        }
    }

    fn unpack_folder_row(
        &self,
        line: Div,
        row_index: usize,
        (id, expanded): (usize, bool),
        depth: usize,
        (matched_count, matched_bytes): (usize, u64),
        cx: &Context<Self>,
    ) -> AnyElement {
        let page = &self.unpack;
        let folder = &page.summary.tree.folders[id];
        let name = folder
            .path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_owned();
        let mut stats = if matched_count == 1 {
            "1 file".to_owned()
        } else {
            number(matched_count) + " files"
        };
        if page.summary.source_kind.has_archives() && !page.filter.is_on() {
            if folder.missing > 0 {
                stats.push_str(&format!(" · {} missing", number(folder.missing)));
            }
            if folder.different > 0 {
                stats.push_str(&format!(" · {} different", number(folder.different)));
            }
        }
        let all_ticked = page.plan.full.contains(&id);
        line.pl(dp(depth as f32 * 16.))
            .child(self.tick_button(
                format!("tick-folder-{id}"),
                all_ticked,
                cx.listener(move |this, _, _, cx| {
                    this.toggle_folder_tick(id, cx);
                }),
            ))
            .child(
                row()
                    .id(("folder", id))
                    .gap_2()
                    .cursor_pointer()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .hover(|style| style.bg(HOVER.rgb()))
                    .child(icon(if expanded { "expand" } else { "chevron" }))
                    .child(label(name).truncate().flex_1())
                    .child(muted(stats).truncate())
                    .child(muted(size(matched_bytes)).w(dp(84.)).text_right())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.unpack.cursor = Some(row_index);
                        let p = &mut this.unpack;
                        p.rows
                            .toggle_folder(&p.summary.tree, id, &p.filter, &p.containers);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn unpack_file_row(
        &self,
        line: Div,
        row_index: usize,
        folder_id: usize,
        offset: usize,
        depth: usize,
        cx: &Context<Self>,
    ) -> AnyElement {
        use veyveytool_unpacker::compare::State;
        let page = &self.unpack;
        let s = &page.summary;
        let file = &s.tree.folders[folder_id].files[offset];
        let name = file
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let file_key = file.key.clone();
        let target = TakeOutTarget::File(file_key.clone());
        let ticked = page.ticked.contains(&target);
        let container_key = ContainerKey {
            file_key: file_key.clone(),
            chain: Vec::new(),
        };
        let expanded = page.rows.open_containers.contains(&container_key);
        let selected = page
            .preview
            .as_ref()
            .is_some_and(|p| p.key == container_key);

        let toggle_key = container_key.clone();
        let select_key = container_key.clone();
        let tick_target = target.clone();
        line.pl(dp(depth as f32 * 16.))
            .child(self.tick_button(
                format!("tick-file-{row_index}"),
                ticked,
                cx.listener(move |this, _, _, cx| {
                    this.toggle_tick(tick_target.clone(), cx);
                }),
            ))
            .child(if file.expandable {
                Button::new(("expand-bnd", row_index))
                    .xsmall()
                    .ghost()
                    .icon(icon(if expanded { "expand" } else { "chevron" }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_container(toggle_key.clone(), cx);
                    }))
                    .into_any_element()
            } else {
                div().w(dp(22.)).flex_shrink_0().into_any_element()
            })
            .child(
                row()
                    .id(("file-row", row_index))
                    .gap_2()
                    .cursor_pointer()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .hover(|style| style.bg(HOVER.rgb()))
                    .when(selected, |r| r.bg(HOVER.rgb()))
                    .child(
                        label(name)
                            .truncate()
                            .flex_1()
                            .when(selected, |l| l.text_color(ACCENT.rgb())),
                    )
                    .when(s.source_kind.has_archives(), |r| {
                        r.child(match file.state {
                            State::Same => muted("Same"),
                            State::Missing => muted("Missing"),
                            State::Different => label("Different").text_color(WARNING.rgb()),
                        })
                    })
                    .child(muted(file.kind.label()).text_size(dp(11.)))
                    .child(muted(size(file.bytes)).w(dp(84.)).text_right())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.unpack.cursor = Some(row_index);
                        this.select_preview(select_key.clone(), cx);
                    })),
            )
            .into_any_element()
    }

    fn unpack_entry_row(
        &self,
        line: Div,
        row_index: usize,
        parent: &ContainerKey,
        entry_idx: usize,
        depth: usize,
        cx: &Context<Self>,
    ) -> AnyElement {
        let page = &self.unpack;
        let Some(ContainerState::Loaded(entries)) = page.containers.get(parent) else {
            return line.into_any_element();
        };
        let Some(entry) = entries.get(entry_idx) else {
            return line.into_any_element();
        };
        let mut chain = parent.chain.clone();
        chain.push(entry_idx);
        let key = ContainerKey {
            file_key: parent.file_key.clone(),
            chain,
        };
        let target = TakeOutTarget::Entry(key.clone());
        let ticked = page.ticked.contains(&target);
        let expanded = page.rows.open_containers.contains(&key);
        let selected = page.preview.as_ref().is_some_and(|p| p.key == key);

        let toggle_key = key.clone();
        let select_key = key.clone();
        let tick_target = target.clone();
        line.pl(dp(depth as f32 * 16.))
            .child(self.tick_button(
                format!("tick-entry-{row_index}"),
                ticked,
                cx.listener(move |this, _, _, cx| {
                    this.toggle_tick(tick_target.clone(), cx);
                }),
            ))
            .child(if entry.expandable {
                Button::new(("expand-inner", row_index))
                    .xsmall()
                    .ghost()
                    .icon(icon(if expanded { "expand" } else { "chevron" }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_container(toggle_key.clone(), cx);
                    }))
                    .into_any_element()
            } else {
                div().w(dp(22.)).flex_shrink_0().into_any_element()
            })
            .child(
                row()
                    .id(("entry-row", row_index))
                    .gap_2()
                    .cursor_pointer()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .hover(|style| style.bg(HOVER.rgb()))
                    .when(selected, |r| r.bg(HOVER.rgb()))
                    .child(
                        label(entry.display.clone())
                            .truncate()
                            .flex_1()
                            .when(selected, |l| l.text_color(ACCENT.rgb())),
                    )
                    .child(muted(entry.kind.label()).text_size(dp(11.)))
                    .child(muted(size(entry.size)).w(dp(84.)).text_right())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.unpack.cursor = Some(row_index);
                        this.select_preview(select_key.clone(), cx);
                    })),
            )
            .into_any_element()
    }

    fn tick_button(
        &self,
        id: String,
        checked: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .id(SharedString::from(id))
            .w(dp(18.))
            .h(dp(18.))
            .flex_shrink_0()
            .rounded(dp(4.))
            .border_1()
            .border_color(if checked { ACCENT.rgb() } else { BORDER.rgb() })
            .when(checked, |d| d.bg(ACCENT.rgb()))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .when(checked, |d| {
                d.child(icon("check").size(dp(12.)).text_color(SURFACE.rgb()))
            })
            .on_click(on_click)
    }

    pub(super) fn unpack_preview_pane(&self, narrow: bool, cx: &Context<Self>) -> Option<Div> {
        let preview = self.unpack.preview.as_ref()?;
        let mut pane = column()
            .gap_2()
            .p_3()
            .bg(SURFACE.rgb())
            .rounded(dp(8.))
            .when(narrow, |d| d.mx_4().mb_2())
            .when(!narrow, |d| d.w(dp(300.)).mr_4().flex_shrink_0());

        pane = pane.child(
            row()
                .gap_2()
                .items_center()
                .child(label(preview.display_name.clone()).truncate().flex_1())
                .child(
                    Button::new("unpack-preview-close")
                        .xsmall()
                        .ghost()
                        .icon(icon("close"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.unpack.preview = None;
                            this.unpack.preview_image = None;
                            cx.notify();
                        })),
                ),
        );

        if let Some(err) = &preview.error {
            return Some(pane.child(label(err.clone()).text_color(BAD.rgb()).text_size(dp(12.))));
        }

        let mut facts = vec![size(preview.size)];
        if let Some(dcx) = &preview.dcx_name {
            facts.push(dcx.clone());
        }
        let tags = capability_tags(preview);
        facts.extend(tags);
        pane = pane.child(muted(facts.join(" · ")).text_size(dp(12.)));

        if let (Some(tex), Some(img_handle)) = (&preview.texture, &self.unpack.preview_image) {
            let meta = format!(
                "{}×{} · {} · {} {}",
                tex.orig_width,
                tex.orig_height,
                tex.format,
                tex.mipmaps,
                if tex.mipmaps == 1 { "mip" } else { "mips" }
            );
            pane = pane.child(muted(meta).text_size(dp(12.))).child(
                div()
                    .w_full()
                    .h(dp(if narrow { 180. } else { 240. }))
                    .rounded(dp(6.))
                    .bg(BORDER.rgb())
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .child(
                        img(img_handle.clone())
                            .max_w_full()
                            .max_h_full()
                            .object_fit(ObjectFit::Contain),
                    ),
            );
        }

        let key = preview.key.clone();
        let can_take = self.unpack.progress.is_none() && self.unpack.output_dir(cx).is_some();
        pane = pane.child(
            row().gap_2().child(
                Button::new("unpack-preview-take")
                    .small()
                    .label("Take out this file")
                    .disabled(!can_take)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let target = if key.chain.is_empty() {
                            TakeOutTarget::File(key.file_key.clone())
                        } else {
                            TakeOutTarget::Entry(key.clone())
                        };
                        this.start_take_out(vec![target], cx);
                    })),
            ),
        );
        Some(pane)
    }

    pub(super) fn unpack_kind_bar(&self, narrow: bool, cx: &Context<Self>) -> Option<Div> {
        use veyveytool_unpacker::repack::FileKind;
        let page = &self.unpack;
        let summary = &page.summary;
        let total = summary.tree.folders[0].count;
        if total == 0 || summary.source_kind == task::SourceKind::Packable {
            return None;
        }
        let present: Vec<_> = FileKind::ALL
            .into_iter()
            .filter_map(|kind| {
                let (count, bytes) = summary.tree.kind_totals[tree::kind_index(kind)];
                (count > 0).then_some((kind, count, bytes))
            })
            .collect();
        if present.len() <= 1 {
            return None;
        }
        let mut bar = row().px_4().gap_1().flex_wrap().items_center().child(
            Button::new("kind-all")
                .xsmall()
                .ghost()
                .label(format!("All {}", number(total)))
                .selected(page.kinds.is_empty())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.unpack.kinds.clear();
                    this.filter_unpack(cx);
                })),
        );
        for (kind, count, bytes) in present {
            let active = page.kinds.contains(&kind);
            let text = if narrow {
                format!("{} {}", kind.label(), number(count))
            } else {
                format!("{} {} · {}", kind.label(), number(count), size(bytes))
            };
            bar = bar.child(
                Button::new(format!("kind-{}", kind.label()))
                    .xsmall()
                    .ghost()
                    .label(text)
                    .tooltip(format!("{} · {}", number(count), size(bytes)))
                    .selected(active)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.unpack.kinds.remove(&kind) {
                            this.unpack.kinds.insert(kind);
                        }
                        this.filter_unpack(cx);
                    })),
            );
        }
        Some(bar)
    }

    pub(super) fn unpack_format_bar(&self, cx: &Context<Self>) -> Option<Div> {
        use veyveytool_unpacker::repack::{
            FileKind, ParamFormat, ScriptFormat, TextFormat, TextureFormat,
        };
        let page = &self.unpack;
        let summary = &page.summary;
        if summary.source_kind == task::SourceKind::Packable || summary.tree.folders[0].count == 0 {
            return None;
        }
        let busy = page.progress.is_some();
        let show = |kind: FileKind| {
            let has_kind = summary.tree.kind_totals[tree::kind_index(kind)].0 > 0;
            // Binders/models/maps/other can contain textures, scripts, text, or params.
            let has_containers = summary.tree.kind_totals[tree::kind_index(FileKind::Models)].0 > 0
                || summary.tree.kind_totals[tree::kind_index(FileKind::Maps)].0 > 0
                || summary.tree.kind_totals[tree::kind_index(FileKind::Other)].0 > 0
                || summary.source_kind == task::SourceKind::SingleFile;
            let allowed = page.kinds.is_empty() || page.kinds.contains(&kind);
            allowed && (has_kind || (has_containers && page.kinds.is_empty()))
        };
        let mut bar = row().px_4().gap_4().flex_wrap().items_center();
        let mut any = false;
        let fmt = page.formats;

        if show(FileKind::Textures) {
            any = true;
            bar = bar.child(self.format_group(
                "Textures",
                busy,
                [
                    (
                        "DDS",
                        fmt.textures == TextureFormat::Dds,
                        TextureFormat::Dds,
                    ),
                    (
                        "PNG",
                        fmt.textures == TextureFormat::Png,
                        TextureFormat::Png,
                    ),
                ],
                |formats, val| formats.textures = val,
                cx,
            ));
        }
        if show(FileKind::Scripts) {
            any = true;
            bar = bar.child(self.format_group(
                "Scripts",
                busy,
                [
                    ("Lua", fmt.scripts == ScriptFormat::Lua, ScriptFormat::Lua),
                    ("Raw", fmt.scripts == ScriptFormat::Raw, ScriptFormat::Raw),
                ],
                |formats, val| formats.scripts = val,
                cx,
            ));
        }
        if show(FileKind::Text) {
            any = true;
            bar = bar.child(self.format_group(
                "Text",
                busy,
                [
                    ("JSON", fmt.text == TextFormat::Json, TextFormat::Json),
                    ("Raw", fmt.text == TextFormat::Raw, TextFormat::Raw),
                ],
                |formats, val| formats.text = val,
                cx,
            ));
        }
        if show(FileKind::Params) {
            any = true;
            bar = bar.child(self.format_group(
                "Params",
                busy,
                [
                    ("CSV", fmt.params == ParamFormat::Csv, ParamFormat::Csv),
                    ("TOML", fmt.params == ParamFormat::Toml, ParamFormat::Toml),
                    ("Raw", fmt.params == ParamFormat::Raw, ParamFormat::Raw),
                ],
                |formats, val| formats.params = val,
                cx,
            ));
        }
        any.then_some(bar)
    }

    fn format_group<T: Copy + 'static, const N: usize>(
        &self,
        title: &'static str,
        busy: bool,
        options: [(&'static str, bool, T); N],
        apply: fn(&mut task::FormatChoices, T),
        cx: &Context<Self>,
    ) -> Div {
        let mut group = row()
            .gap_1()
            .items_center()
            .child(muted(title).text_size(dp(12.)).pr_1());
        for (name, active, val) in options {
            group = group.child(
                Button::new(format!("fmt-{title}-{name}"))
                    .xsmall()
                    .ghost()
                    .label(name)
                    .selected(active)
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        apply(&mut this.unpack.formats, val);
                        let saved = this.unpack.formats;
                        cx.background_executor()
                            .spawn(async move { task::save_formats(saved) })
                            .detach();
                        cx.notify();
                    })),
            );
        }
        group
    }

    pub(super) fn unpack_result_bar(&self, cx: &Context<Self>) -> Option<Div> {
        let res = self.unpack.result.as_ref()?;
        let open_dir = res.open_dir.clone();
        let err_count = res.errors.len();
        let note = res.notes.first().cloned();
        let blocked = res.blocked_game_dir;
        let is_repack = res.is_repack;
        let mut bar = row()
            .px_4()
            .py_1()
            .gap_2()
            .flex_wrap()
            .items_center()
            .bg(SURFACE.rgb())
            .child(label(res.summary.clone()).text_color(if err_count > 0 {
                WARNING.rgb()
            } else {
                GOOD.rgb()
            }));
        if !blocked {
            bar = bar.child(
                Button::new("unpack-open-folder")
                    .xsmall()
                    .label("Open folder")
                    .on_click(move |_, _, cx| {
                        cx.reveal_path(&open_dir);
                    }),
            );
        }
        if let Some(folder) = res.repackable.clone() {
            bar = bar.child(
                Button::new("unpack-result-repack")
                    .xsmall()
                    .label("Repack")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let folder = folder.display().to_string();
                        this.set_unpack_field(0, folder, window, cx);
                    })),
            );
        }
        if blocked {
            bar = bar.child(
                Button::new("unpack-allow-game-dir")
                    .xsmall()
                    .label(if is_repack {
                        "Repack into game folder"
                    } else {
                        "Write into game folder"
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if is_repack {
                            this.start_repack(true, cx);
                        } else {
                            this.take_out_planned(true, cx);
                        }
                    })),
            );
        }
        if err_count > 0 && !blocked {
            bar = bar.child(
                Button::new("unpack-result-errors")
                    .xsmall()
                    .ghost()
                    .label(format!(
                        "{} {}",
                        number(err_count),
                        if err_count == 1 { "error" } else { "errors" }
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.unpack.category = 5;
                        this.unpack.scroll = UniformListScrollHandle::new();
                        cx.notify();
                    })),
            );
        }
        if let Some(note) = note {
            bar = bar.child(
                label(note)
                    .text_color(WARNING.rgb())
                    .text_size(dp(12.))
                    .truncate(),
            );
        }
        bar = bar.child(div().flex_1()).child(
            Button::new("unpack-result-dismiss")
                .xsmall()
                .ghost()
                .icon(icon("close"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.unpack.result = None;
                    cx.notify();
                })),
        );
        Some(bar)
    }
}

pub(super) fn build_preview_image(preview: &PreviewData) -> Option<Arc<RenderImage>> {
    let tex = preview.texture.as_ref()?;
    let buf = image::RgbaImage::from_raw(tex.width, tex.height, tex.bgra.clone())?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
}

fn capability_tags(p: &PreviewData) -> Vec<String> {
    let c = p.capabilities;
    let mut out = Vec::new();
    if c.binder {
        out.push("Binder".into());
    }
    if c.tpf {
        out.push("TPF".into());
    }
    if c.dds {
        out.push("DDS".into());
    }
    if c.lua_decompile {
        out.push("Lua 5.0".into());
    } else if c.lua_source {
        out.push("Lua".into());
    }
    if c.esd {
        out.push("ESD".into());
    }
    if c.fmg {
        out.push("FMG".into());
    }
    if c.param {
        out.push("PARAM".into());
    }
    out
}
