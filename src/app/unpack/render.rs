//! Tree rows, archive sidebar, and texture/capabilities preview for the Unpack tab.
use super::task::{PreviewData, TakeOutTarget};
use super::tree::{ContainerKey, ContainerState, Row};
use super::*;
use gpui::RenderImage;

impl Desktop {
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
        let compared = s.compared();
        let shown = [
            true,
            compared && counts[1] > 0,
            counts[2] > 0,
            compared && counts[3] > 0,
            counts[4] > 0,
            counts[5] > 0,
            category == 6,
        ];
        let mut bar = row().min_h(dp(24.)).gap_1().flex_wrap().items_center();
        if shown[1..].contains(&true) {
            for (index, title) in [
                "Files",
                "Missing",
                "Different",
                "Extra",
                "Unknown",
                "Errors",
                "Changed",
            ]
            .into_iter()
            .enumerate()
            .filter(|(index, _)| shown[*index])
            {
                bar = bar.child(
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
        } else if page.ticked.is_empty() {
            bar = bar.child(muted(files(page.plan.targets.len())));
        }
        if category == 0 && !page.ticked.is_empty() {
            bar = bar
                .child(muted(format!("{} selected", number(page.ticked.len()))))
                .child(
                    Button::new("unpack-clear-ticks")
                        .xsmall()
                        .ghost()
                        .icon(icon("close"))
                        .accessibility_label("Clear selection")
                        .tooltip("Clear selection")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.unpack.ticked.clear();
                            this.unpack.refresh_plan();
                            cx.notify();
                        })),
                );
        }
        let count = counts[category];
        let view = column().flex_1().min_w_0().min_h_0().gap_2().child(bar);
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
            // The ticks sit in the margin of the page.
            div()
                .flex_1()
                .min_h_0()
                .relative()
                .when(category == 0, |d| d.ml(dp(-8.)))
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
        let line = row().w_full().gap_1().h(dp(34.)).pr_2().items_center();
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
        let mut stats = files(matched_count);
        if page.summary.compared() && !page.filter.is_on() {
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
                    .icon(icon(if expanded { "expand" } else { "chevron" }).size(dp(16.)))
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
                    .when(s.compared(), |r| {
                        r.children(match file.state {
                            State::Same => None,
                            State::Missing => Some(muted("Missing")),
                            State::Different => Some(label("Different").text_color(WARNING.rgb())),
                        })
                    })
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
        #[cfg(feature = "launch")]
        let line = if entry.is_texture {
            let key = key.clone();
            line.on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                this.drop_pictures(paths, Some(key.clone()), window, cx);
            }))
        } else {
            line
        };
        let ticked = page.ticked.contains(&target) || page.goes_with_another(&target);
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
                    .icon(icon(if expanded { "expand" } else { "chevron" }).size(dp(16.)))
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
        let quiet = !checked && self.unpack.ticked.is_empty();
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
            // Only once there is something to do with it.
            .when(quiet, |d| {
                d.invisible().group_hover("unpack-row", |d| d.visible())
            })
            .when(checked, |d| {
                d.child(icon("check").size(dp(12.)).text_color(SURFACE.rgb()))
            })
            .on_click(on_click)
    }

    /// What is selected, what has been written, and where to and how the
    /// files go.
    pub(super) fn unpack_details(
        &self,
        stacked: bool,
        narrow: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let summary = &self.unpack.summary;
        let pane = column()
            .gap_5()
            .children(self.unpack_changes(cx))
            .children(self.unpack_result(cx))
            .children(self.unpack_preview(cx))
            .child(self.unpack_output(cx))
            .when(summary.source_kind != SourceKind::Packable, |pane| {
                pane.children(self.unpack_formats(cx))
            });
        div()
            .flex_shrink_0()
            .min_h_0()
            .map(|d| {
                if stacked {
                    d.w_full().max_h(relative(0.45))
                } else {
                    d.w(dp(if narrow { 264. } else { 320. }))
                }
            })
            .overflow_y_scrollbar()
            .child(pane)
            .into_any_element()
    }

    fn unpack_output(&self, cx: &Context<Self>) -> Div {
        let page = &self.unpack;
        let fields = page.inputs.as_ref().unwrap();
        let busy = page.progress.is_some();
        let summary = &page.summary;
        column()
            .gap_2()
            .child(muted("Output"))
            .child(
                row()
                    .gap_2()
                    .child(Input::new(&fields[1]).flex_1().disabled(busy))
                    .child(
                        Button::new("unpack-browse-out")
                            .ghost()
                            .icon(icon("folder"))
                            .accessibility_label("Choose the output folder")
                            .tooltip("Choose the output folder")
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.browse_unpack_output(window, cx)
                            })),
                    ),
            )
            .children(summary.free.map(|free| {
                if summary.source_kind.has_archives() && free < page.needed() {
                    label(format!("Not enough space · {} free", size(free)))
                        .text_size(dp(12.))
                        .text_color(BAD.rgb())
                } else {
                    muted(format!("{} free", size(free))).text_size(dp(12.))
                }
            }))
    }

    fn unpack_changes(&self, cx: &Context<Self>) -> Option<Div> {
        let page = &self.unpack;
        if !page.summary.updated || page.dismissed || page.progress.is_some() {
            return None;
        }
        let count = page.summary.changed.len();
        let title = row()
            .gap_2()
            .child(if count == 0 {
                label("Game updated").flex_1()
            } else {
                label("Game updated").flex_1().text_color(WARNING.rgb())
            })
            .child(
                Button::new("dismiss-update")
                    .xsmall()
                    .ghost()
                    .icon(icon("close"))
                    .accessibility_label("Dismiss")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.unpack.dismissed = true;
                        cx.notify();
                    })),
            );
        let section = column().gap_2().child(title);
        Some(if count == 0 {
            section.child(muted("No unpacked files changed"))
        } else {
            section.child(
                row().child(
                    Button::new("show-changed")
                        .small()
                        .label(format!("What changed ({})", number(count)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.unpack.category = 6;
                            this.unpack.scroll = UniformListScrollHandle::new();
                            cx.notify();
                        })),
                ),
            )
        })
    }

    fn unpack_preview(&self, cx: &Context<Self>) -> Option<Div> {
        let preview = self.unpack.preview.as_ref()?;
        let mut pane = column().gap_2();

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
                    .h(dp(240.))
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

        #[cfg_attr(not(feature = "launch"), expect(unused_mut))]
        let mut actions = row().gap_2().flex_wrap();
        #[cfg(feature = "launch")]
        if preview.texture.is_some() {
            let mut key = preview.key.clone();
            if preview.capabilities.tpf {
                key.chain.push(0);
            }
            actions = actions.children(self.texture_controls(key.clone(), cx));
            pane = pane.children(self.texture_error()).on_drop(cx.listener(
                move |this, paths: &ExternalPaths, window, cx| {
                    this.drop_pictures(paths, Some(key.clone()), window, cx);
                },
            ));
        }
        let key = preview.key.clone();
        let can_take = self.unpack.progress.is_none() && self.unpack.output_dir(cx).is_some();
        pane = pane.child(
            actions.child(
                Button::new("unpack-preview-take")
                    .small()
                    .label("Unpack this file")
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

    pub(super) fn unpack_kind_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let page = &self.unpack;
        let tree = &page.summary.tree;
        let present: Vec<_> = FileKind::ALL
            .into_iter()
            .map(|kind| (kind, tree.kind_totals[tree::kind_index(kind)].0))
            .filter(|(_, count)| *count > 0)
            .collect();
        if present.len() < 2 {
            return None;
        }
        let chosen = page.kinds.first().copied();
        let all = tree.folders[0].count;
        let choices = std::iter::once((None, all))
            .chain(present.into_iter().map(|(kind, count)| (Some(kind), count)))
            .map(|(kind, count)| {
                let text = kind.map_or("All files", FileKind::label);
                Choice::new(text, Action::Unpack(UnpackAction::Kind(kind)))
                    .checked(kind == chosen)
                    .note(number(count))
            })
            .collect();
        let button = Button::new("unpack-kind").label(chosen.map_or("All files", FileKind::label));
        Some(Self::choose_with(button, Anchor::TopLeft, choices, cx))
    }

    fn unpack_formats(&self, cx: &Context<Self>) -> Option<Div> {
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
        let mut bar = column().gap_1();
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
        let mut group = row().gap_1().items_center().child(muted(title).flex_1());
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

    fn unpack_result(&self, cx: &Context<Self>) -> Option<Div> {
        let res = self.unpack.result.as_ref()?;
        let open_dir = res.open_dir.clone();
        let err_count = res.errors.len();
        let note = res.notes.first().cloned();
        let blocked = res.blocked_game_dir;
        let is_repack = res.is_repack;
        let title = row()
            .gap_2()
            .items_start()
            .child(
                label(res.summary.clone())
                    .flex_1()
                    .min_w_0()
                    .text_color(if err_count > 0 {
                        WARNING.rgb()
                    } else {
                        GOOD.rgb()
                    }),
            )
            .child(
                Button::new("unpack-result-dismiss")
                    .xsmall()
                    .ghost()
                    .icon(icon("close"))
                    .accessibility_label("Dismiss")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.unpack.result = None;
                        cx.notify();
                    })),
            );
        let mut bar = row().gap_2().flex_wrap();
        if !blocked {
            bar = bar.child(
                Button::new("unpack-open-folder")
                    .small()
                    .label("Open folder")
                    .on_click(move |_, _, cx| {
                        cx.reveal_path(&open_dir);
                    }),
            );
        }
        let folder = res.repackable.clone();
        // The open folder has its button at the top.
        let folder = folder.filter(|folder| *folder != self.unpack.summary.source_path);
        if let Some(folder) = folder.clone().filter(|_| !blocked) {
            bar = bar.child(
                Button::new("unpack-result-repack")
                    .small()
                    .label("Repack")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.start_repack(Some(folder.clone()), false, cx);
                    })),
            );
        }
        if blocked {
            bar = bar.child(
                Button::new("unpack-allow-game-dir")
                    .small()
                    .label(if is_repack {
                        "Repack into game folder"
                    } else {
                        "Write into game folder"
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if is_repack {
                            this.start_repack(folder.clone(), true, cx);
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
        Some(
            column()
                .gap_2()
                .child(title)
                .children(note.map(|note| label(note).text_size(dp(12.)).text_color(WARNING.rgb())))
                .child(bar),
        )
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
