use super::*;

impl Desktop {
    pub(super) fn ai_view(
        &mut self,
        context: FeatureContext,
        title: Title,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(placeholder) = self.placeholder(title) {
            return placeholder;
        }
        let Some(data) = self.current(title) else {
            return div().into_any_element();
        };
        if data.scripts.is_empty() {
            let mut view = column().p_4().gap_2().child(card_title(data.enemy.label()));
            for note in &data.notes {
                view = view.child(muted(note.clone()));
            }
            return view.into_any_element();
        }
        let script_index = self.inspector.ai.script.min(data.scripts.len() - 1);
        let script = &data.scripts[script_index];
        let function_index = self
            .inspector
            .ai
            .function
            .filter(|f| *f < script.functions.len())
            .or_else(|| script.activate())
            .unwrap_or(0);
        let mut header = row()
            .flex_shrink_0()
            .gap_1()
            .p_2()
            .flex_wrap()
            .border_b_1()
            .border_color(rgb(DIVIDER));
        header = header.child(
            label(
                data.enemy
                    .names
                    .first()
                    .cloned()
                    .unwrap_or_else(|| data.enemy.model()),
            )
            .text_size(px(13.)),
        );
        let script_label = |s: &veyveytool_inspector::Script| {
            if s.file.ends_with(".esd") {
                "State script".to_owned()
            } else {
                format!(
                    "{} script",
                    s.file
                        .trim_end_matches(".lua")
                        .split_once('_')
                        .map(|(_, kind)| kind)
                        .unwrap_or("battle")
                )
            }
        };
        if data.scripts.len() == 1 {
            header = header.child(label(script_label(script)).text_size(px(12.)));
        } else {
            let desktop = cx.entity();
            let choices: Vec<_> = data
                .scripts
                .iter()
                .enumerate()
                .map(|(i, s)| (i, format!("{} · {}", script_label(s), s.file)))
                .collect();
            header = header.child(
                Button::new("script-picker")
                    .small()
                    .ghost()
                    .label(script_label(script))
                    .dropdown_caret(true)
                    .dropdown_menu(move |mut menu, _, _| {
                        for (i, name) in &choices {
                            let desktop = desktop.clone();
                            let i = *i;
                            menu = menu.item(
                                PopupMenuItem::new(name.clone())
                                    .checked(i == script_index)
                                    .on_click(move |_, window, cx| {
                                        desktop.update(cx, |this, cx| {
                                            this.inspector_action(
                                                InspectorAction::Script(i),
                                                window,
                                                cx,
                                            );
                                        })
                                    }),
                            );
                        }
                        menu
                    }),
            );
        }
        header = header
            .child(muted(script.battle_id.to_string()).text_size(px(10.)))
            .child(div().flex_1())
            .children(
                [
                    (
                        AiMode::Fight,
                        "At this position",
                        "What it does where the player stands",
                    ),
                    (
                        AiMode::Tree,
                        "Behavior tree",
                        "Phase, position and distance, then its attacks",
                    ),
                    (
                        AiMode::Flow,
                        "Function flow",
                        "The selected function in plain English",
                    ),
                    (AiMode::Raw, "Code", "Technical views of the decompiled Lua"),
                ]
                .map(|(mode, text, tip)| {
                    self.chip(
                        format!("ai-mode-{mode:?}"),
                        text,
                        InspectorAction::AiMode(mode),
                        self.inspector.ai.mode == mode
                            || (mode == AiMode::Raw
                                && matches!(self.inspector.ai.mode, AiMode::Source | AiMode::Lua)),
                        cx,
                    )
                    .tooltip(tip)
                }),
            );
        if matches!(
            self.inspector.ai.mode,
            AiMode::Raw | AiMode::Source | AiMode::Lua
        ) {
            header = header.child(
                row().gap_1().children(
                    [
                        (AiMode::Raw, "Lua flowchart"),
                        (AiMode::Source, "Pseudo-Lua"),
                        (AiMode::Lua, "Raw Lua"),
                    ]
                    .map(|(mode, text)| {
                        self.chip(
                            format!("code-mode-{mode:?}"),
                            text,
                            InspectorAction::AiMode(mode),
                            self.inspector.ai.mode == mode,
                            cx,
                        )
                        .xsmall()
                        .tooltip(if mode == AiMode::Lua { "Whole script reconstructed from bytecode. Original comments and local names are unavailable; output may contain pseudo-Lua." } else { "Decompiled function" })
                    }),
                ),
            );
        }
        let desktop = cx.entity();
        header = header.child(
            Button::new("symbol-names-menu")
                .ghost()
                .xsmall()
                .label("Names")
                .dropdown_caret(true)
                .dropdown_menu(move |menu, _, _| {
                    menu.item(Self::menu_action(
                        &desktop,
                        "Export names…",
                        Action::Inspector(InspectorAction::Label(labels::Edit::Export)),
                    ))
                    .item(Self::menu_action(
                        &desktop,
                        "Import names…",
                        Action::Inspector(InspectorAction::Label(labels::Edit::Import)),
                    ))
                }),
        );
        let editor = self.label_editor(cx);
        if let Some(error) = &script.error {
            return column()
                .size_full()
                .child(header)
                .child(column().p_4().child(muted(error.clone())))
                .into_any_element();
        }
        // Acts are selected in the adjacent list; these are the other functions.
        let mut functions = row()
            .flex_shrink_0()
            .gap_1()
            .px_2()
            .py_1()
            .flex_wrap()
            .border_b_1()
            .border_color(rgb(DIVIDER));
        for (i, f) in script.functions.iter().enumerate() {
            if f.depth == 0 || script.acts.iter().any(|act| act.function == i) {
                continue;
            }
            let short = f
                .name
                .rsplit(['_', '.'])
                .next()
                .unwrap_or(&f.name)
                .to_owned();
            let scope = labels::scope(title, &data, script_index, Some(i));
            let short = self
                .inspector
                .labels
                .book
                .name(&scope.key(veyveytool_labels::Kind::Function, &f.name))
                .unwrap_or(&short)
                .to_owned();
            let label_text = if f.attacks.is_empty() {
                short
            } else {
                format!("{short} · {}", f.attacks.len())
            };
            functions = functions.child(
                self.chip(
                    format!("fn-{i}"),
                    label_text,
                    InspectorAction::Function(i),
                    i == function_index,
                    cx,
                )
                .tooltip(f.name.clone())
                .context_menu(self.symbol_menu(scope, format!("{}()", f.name), cx)),
            );
        }
        if script.file.ends_with(".esd") {
            let desktop = cx.entity();
            let choices: Vec<_> = script
                .functions
                .iter()
                .enumerate()
                .map(|(i, function)| {
                    (
                        i,
                        format!(
                            "State group {}",
                            self.inspector
                                .labels
                                .book
                                .name(
                                    &labels::scope(title, &data, script_index, Some(i))
                                        .key(veyveytool_labels::Kind::StateGroup, &function.name)
                                )
                                .map(str::to_owned)
                                .unwrap_or_else(|| {
                                    veyveytool_inspector::fight::human::esd_group(
                                        function.name.trim_start_matches("StateGroup_"),
                                    )
                                })
                        ),
                    )
                })
                .collect();
            functions = row()
                .px_2()
                .py_1()
                .border_b_1()
                .border_color(rgb(DIVIDER))
                .child(
                    Button::new("state-group-picker")
                        .small()
                        .ghost()
                        .label(choices[function_index].1.clone())
                        .dropdown_caret(true)
                        .dropdown_menu(move |mut menu, _, _| {
                            for (i, name) in &choices {
                                let desktop = desktop.clone();
                                let i = *i;
                                menu = menu.item(
                                    PopupMenuItem::new(name.clone())
                                        .checked(i == function_index)
                                        .on_click(move |_, window, cx| {
                                            desktop.update(cx, |this, cx| {
                                                this.inspector_action(
                                                    InspectorAction::Function(i),
                                                    window,
                                                    cx,
                                                );
                                            })
                                        }),
                                );
                            }
                            menu
                        }),
                );
        }
        let function = &script.functions[function_index];
        // Dark Souls II's ezstate AI has no acts to weigh: every mode but
        // the source shows its state flowchart.
        let esd = script.file.ends_with(".esd");
        let body = match self.inspector.ai.mode {
            AiMode::Source => {
                self.lua_view(title, &data, script_index, Some(function_index), window, cx)
            }
            AiMode::Lua => self.lua_view(title, &data, script_index, None, window, cx),
            _ if esd => column()
                .size_full()
                .child(div().flex_1().min_h_0().child(self.flowchart(
                    function,
                    title,
                    script_index,
                    function_index,
                    window,
                    cx,
                )))
                .into_any_element(),
            AiMode::Raw => {
                self.flowchart(function, title, script_index, function_index, window, cx)
            }
            AiMode::Flow => {
                self.flowchart(function, title, script_index, function_index, window, cx)
            }
            AiMode::Fight => self.fight_view(context, title, &data, script_index, window, cx),
            AiMode::Tree => self.tree_view(context, title, &data, script_index, window, cx),
        };
        let acts = self.acts_view(
            context,
            title,
            &data,
            script_index,
            function_index,
            window,
            cx,
        );
        column()
            .size_full()
            .child(header)
            .children(editor)
            .when(
                matches!(
                    self.inspector.ai.mode,
                    AiMode::Flow | AiMode::Raw | AiMode::Source
                ) || esd,
                |c| c.child(functions),
            )
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .child(div().flex_1().min_w_0().h_full().child(body))
                    .when(
                        !matches!(self.inspector.ai.mode, AiMode::Lua | AiMode::Tree) && !esd,
                        |r| {
                            r.child(
                                div()
                                    .w(px(300.))
                                    .h_full()
                                    .flex_shrink_0()
                                    .border_l_1()
                                    .border_color(rgb(DIVIDER))
                                    .child(acts),
                            )
                        },
                    ),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn flowchart(
        &mut self,
        function: &FunctionView,
        title: Title,
        script_index: usize,
        function_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "viewer3d")]
        self.ensure_thumbnails(cx);
        let data = self.current(title).expect("selected enemy data");
        let scope = labels::scope(title, &data, script_index, Some(function_index));
        let key = graph::Key {
            source: self.inspector.source_key(title, &data, script_index),
            title,
            enemy: self.inspector.enemies.selected[&title],
            script: script_index,
            function: function_index,
            mode: self.inspector.ai.mode,
        };
        let geometry = if let Some(geometry) = self.inspector.graphs.flows.get(&key) {
            geometry.clone()
        } else {
            let function = if key.mode == AiMode::Flow && !function.name.starts_with("StateGroup_")
            {
                let data = self.current(title).expect("selected enemy data");
                self.fight_for(title, &data, script_index)
                    .flowchart(function)
            } else {
                function.clone()
            };
            let geometry = Arc::new(graph::FlowGeometry::new(
                function,
                key.mode != AiMode::Flow,
                &self.inspector.labels.book,
                &scope,
                cx,
            ));
            self.inspector
                .graphs
                .flows
                .insert(key.clone(), geometry.clone());
            geometry
        };
        let view_key = format!("{key:?}/{:?}", window.window_handle().window_id());
        let (scale, offset) = self.graph_camera(&view_key, geometry.size, cx);
        let graph = &geometry.function.graph;
        let rects = &geometry.rects;
        let edges = &geometry.edges;
        let lines_of = |id| geometry.lines(id);
        let [width, height] = geometry.size;
        let paint_geometry = geometry.clone();
        let lines_canvas = canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, window, _| {
                let o = bounds.origin;
                let at = |x: f32, y: f32| point(o.x + px(x * scale), o.y + px(y * scale));
                for (from, to, label, back) in &paint_geometry.edges {
                    let (fx, fy, fw, fh) = paint_geometry.rects[*from];
                    let (tx, ty, tw, _) = paint_geometry.rects[*to];
                    let color = match *label {
                        "yes" => YES,
                        "no" => NO,
                        _ => 0x6e7681,
                    };
                    let mut line = PathBuilder::stroke(px(1.6 * scale));
                    if *back {
                        line = line.dash_array(&[px(4. * scale), px(3. * scale)]);
                        let right = fx.max(tx) + fw.max(tw) + 18.;
                        line.move_to(at(fx + fw, fy + fh / 2.));
                        line.line_to(at(right, fy + fh / 2.));
                        line.line_to(at(right, ty + 12.));
                        line.line_to(at(tx + tw, ty + 12.));
                    } else {
                        let start = (
                            fx + fw / 2.
                                + if *label == "no" {
                                    40.
                                } else if *label == "yes" {
                                    -40.
                                } else {
                                    0.
                                },
                            fy + fh,
                        );
                        let end = (tx + tw / 2., ty);
                        let mid = start.1 + (GAP_Y / 2.).min((end.1 - start.1) / 2.);
                        line.move_to(at(start.0, start.1));
                        line.line_to(at(start.0, mid));
                        line.line_to(at(end.0, mid));
                        line.line_to(at(end.0, end.1));
                    }
                    if let Ok(path) = line.build() {
                        window.paint_path(path, rgb(color));
                    }
                    // Arrow head.
                    let (ax, ay) = if *back {
                        (tx + tw, ty + 12.)
                    } else {
                        (tx + tw / 2., ty)
                    };
                    let mut head = PathBuilder::fill();
                    if *back {
                        head.move_to(at(ax, ay));
                        head.line_to(at(ax + 7., ay - 4.));
                        head.line_to(at(ax + 7., ay + 4.));
                    } else {
                        head.move_to(at(ax, ay));
                        head.line_to(at(ax - 4., ay - 7.));
                        head.line_to(at(ax + 4., ay - 7.));
                    }
                    head.close();
                    if let Ok(path) = head.build() {
                        window.paint_path(path, rgb(color));
                    }
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .w(px(width * scale))
        .h(px(height * scale));
        let mut surface = div()
            .relative()
            .w(px(width * scale))
            .h(px(height * scale))
            .child(lines_canvas);
        for (id, block) in graph.blocks.iter().enumerate() {
            if !geometry.reachable[id] {
                continue;
            }
            let (x, y, w, h) = rects[id];
            if !self.inspector.graphs.views[&view_key].visible(rects[id]) {
                continue;
            }
            let border = if matches!(block.exit, Exit::Branch { .. }) {
                DECISION
            } else {
                DIVIDER
            };
            let plain =
                key.mode == AiMode::Flow || geometry.function.name.starts_with("StateGroup_");
            let title_attack = (plain && !matches!(block.exit, Exit::Branch { .. }))
                .then(|| block.stmts.iter().find_map(|s| s.attacks.first()))
                .flatten()
                .map(|a| a.animation);
            let title_text = if let Some(animation) = title_attack {
                self.attack_label(
                    self.context().game,
                    &self.current(title).expect("selected enemy"),
                    u64::from(animation),
                )
            } else if plain {
                self.behavior_line(title, script_index, &geometry.titles[id], None)
            } else {
                geometry.titles[id].clone()
            };
            let title_text = self.named_text(&scope, &title_text);
            let full_title = format!("{}\n{}", title_text, geometry.originals[id]);
            let title_text = if title_text.chars().count() > 84 {
                format!("{}…", title_text.chars().take(81).collect::<String>())
            } else {
                title_text
            };
            let heading = div()
                .id(SharedString::from(format!("flow-heading-{id}")))
                .tooltip(move |window, cx| {
                    gpui::component::tooltip::Tooltip::new(full_title.clone()).build(window, cx)
                })
                .text_size(px(if plain { 12. * scale } else { 10. * scale }))
                .line_height(px(17. * scale))
                .text_color(rgb(if plain { TEXT } else { MUTED }))
                .h(px(if plain { 34. * scale } else { 16. * scale }))
                .overflow_hidden()
                .child(title_text);
            let heading = if let Some(animation) = title_attack {
                heading
                    .id(SharedString::from(format!("flow-title-{id}")))
                    .text_color(rgb(ATTACK))
                    .cursor_pointer()
                    .child(muted(format!(" · a{animation}")).text_size(px(10. * scale)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.inspector_action(
                            InspectorAction::Animation(u64::from(animation)),
                            window,
                            cx,
                        );
                    }))
                    .into_any_element()
            } else {
                heading.into_any_element()
            };
            #[cfg(feature = "viewer3d")]
            let preview = if plain {
                let data = self.current(title).expect("selected enemy");
                let animation = graph::act_number(&geometry.titles[id])
                    .and_then(|act| {
                        data.scripts[script_index]
                            .acts
                            .iter()
                            .find(|a| a.number == act)
                    })
                    .and_then(|act| data.scripts[script_index].functions.get(act.function))
                    .and_then(|f| f.attacks.first())
                    .map(|a| u64::from(a.animation))
                    .or(title_attack.map(u64::from));
                animation.map(|animation| {
                    self.act_thumbnail(title, &data, Some(animation), false)
                        .absolute()
                        .left(px(8. * scale))
                        .top(px(8. * scale))
                        .w(px(72. * scale))
                        .h(px(72. * scale))
                })
            } else {
                None
            };
            let mut node = column()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .absolute()
                .left(px(x * scale))
                .top(px(y * scale))
                .w(px(w * scale))
                .h(px(h * scale))
                .px(px(8. * scale))
                .py(px(4. * scale))
                .bg(rgb(SURFACE))
                .border(px(scale))
                .border_color(rgb(border))
                .rounded(px(6. * scale))
                .overflow_hidden()
                .child(heading);
            #[cfg(feature = "viewer3d")]
            if let Some(preview) = preview {
                node = node.pl(px(88. * scale)).child(preview);
            }
            for (i, (text, attack)) in lines_of(id).iter().enumerate() {
                let line = div()
                    .h(px(LINE_H * scale))
                    .text_size(px(11.5 * scale))
                    .line_height(px(LINE_H * scale))
                    .when(!plain, |d| d.font_family("monospace"))
                    .truncate()
                    .flex()
                    .items_center()
                    .gap(px(4. * scale))
                    .child(if plain {
                        div()
                            .truncate()
                            .child(self.behavior_line(title, script_index, text, *attack))
                            .into_any_element()
                    } else {
                        div()
                            .truncate()
                            .child(geometry.code[id][i].element())
                            .into_any_element()
                    })
                    .children(attack.filter(|_| plain).map(|id| {
                        muted(format!("a{id}"))
                            .text_size(px(10. * scale))
                            .flex_shrink_0()
                    }));
                let expand = text.starts_with("… ") || text == "Show less";
                if expand {
                    let key = key.clone();
                    node = node.child(
                        line.id(SharedString::from(format!("flow-expand-{id}")))
                            .text_color(rgb(MUTED))
                            .cursor_pointer()
                            .hover(|s| s.text_color(rgb(TEXT)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.inspector_action(
                                    InspectorAction::ExpandNode(key.clone(), id),
                                    window,
                                    cx,
                                );
                            })),
                    );
                    continue;
                }
                node = node.child(match *attack {
                    Some(animation) => line
                        .id(SharedString::from(format!("flow-attack-{id}-{i}")))
                        .text_color(rgb(ATTACK))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(HOVER)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.inspector_action(
                                InspectorAction::Animation(u64::from(animation)),
                                window,
                                cx,
                            )
                        }))
                        .into_any_element(),
                    None => line.text_color(rgb(TEXT)).into_any_element(),
                });
            }
            match &block.exit {
                Exit::Branch { .. } if !plain => {
                    node = node.child(
                        div()
                            .mt(px(4. * scale))
                            .text_size(px(11.5 * scale))
                            .font_family("monospace")
                            .text_color(rgb(DECISION))
                            .truncate()
                            .child(geometry.conditions[id].element()),
                    );
                }
                Exit::Return
                    if !geometry.function.name.starts_with("StateGroup_")
                        && block.stmts.iter().all(|s| !s.text.starts_with("return")) =>
                {
                    node = node.child(muted("end").text_size(px(11. * scale)));
                }
                _ => {}
            }
            surface = surface.child(
                node.id(SharedString::from(format!("symbol-node-{id}")))
                    .context_menu(self.symbol_menu(
                        scope.clone(),
                        geometry.originals[id].clone(),
                        cx,
                    )),
            );
        }
        // Yes/no labels next to each decision's outgoing edges.
        for (from, _, label, back) in edges {
            if label.is_empty() || *back {
                continue;
            }
            let (x, y, w, h) = rects[*from];
            let dx = if *label == "no" { 46. } else { -66. };
            surface = surface.child(
                div()
                    .absolute()
                    .left(px((x + w / 2. + dx) * scale))
                    .top(px((y + h + 2.) * scale))
                    .text_size(px(10. * scale))
                    .text_color(rgb(if *label == "yes" { YES } else { NO }))
                    .child(*label),
            );
        }
        self.graph_surface(
            view_key,
            geometry.size,
            offset,
            surface.into_any_element(),
            cx,
        )
    }
}
