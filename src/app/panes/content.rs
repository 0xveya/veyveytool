use super::*;

impl Desktop {
    pub(super) fn controls_view(
        &mut self,
        context: FeatureContext,
        kind: ControlPane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let feature = self.workspace.ensure(context);
        let filter = feature.filter.to_lowercase();
        let inputs = feature.inputs.clone();
        let ready = self.controls_ready(context);
        let values = self
            .snapshot
            .values
            .iter()
            .find(|(s, _)| *s == context.section)
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        let mut content = column().px_3().py_1();
        let mut rows = Vec::new();
        // One-shot actions (Die, Rest, Kill…) read best as named buttons.
        let mut units = Vec::new();
        let mut count = 0;
        for (index, command) in catalog::controls(context.game, context.section)
            .iter()
            .enumerate()
        {
            let name = command.to_string();
            if !control_visible(kind, command) || !name.to_lowercase().contains(&filter) {
                continue;
            }
            count += 1;
            let value = values
                .get(index)
                .and_then(|v| v.clone())
                .unwrap_or_default();
            if matches!(command, Command::Unit(_)) {
                units.push(
                    self.button(
                        format!("unit-{index}"),
                        name,
                        Action::Control(context, index, false),
                        ready,
                        cx,
                    )
                    .when_some(self.landing_color(context, Some(index)), |s, color| {
                        s.border_2().border_color(color)
                    }),
                );
                continue;
            }
            let draft = inputs.get(index).cloned().unwrap_or_default();
            rows.push(self.control_row(context, index, command, &value, draft, ready, window, cx));
        }
        if !units.is_empty() {
            content = content.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
                    .children(units),
            );
        }
        content = content.children(rows);
        content = self.append_controls_extras(
            content, context, kind, &filter, ready, &mut count, window, cx,
        );
        let scroll = self
            .ui
            .scrolls
            .entry(format!("controls-{context:?}-{kind:?}"))
            .or_default()
            .clone();
        div()
            .id(SharedString::from(format!("controls-scroll-{kind:?}")))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .vertical_scrollbar(&scroll)
            .child(content)
            .into_any_element()
    }

    fn controls_ready(&self, context: FeatureContext) -> bool {
        self.practice.pending.is_none()
            && (context.game != Game::DarkSouls1 || self.snapshot.ds1_ready)
            && (context.game != Game::DarkSouls1
                || context.section != Section::Target
                || self.snapshot.ds1_settings.target_polling && self.snapshot.target.is_some())
            && (context.section == Section::AttachOptions
                || self.snapshot.connection.is_some() && self.snapshot.game == Some(context.game))
    }

    fn control_copy_button(
        &self,
        context: FeatureContext,
        index: usize,
        command: &Command,
        name: &str,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if context.section == Section::AttachOptions {
            return None;
        }
        let key = command.key().filter(|key| {
            veyveytool_core::game::commands(context.game)
                .get_command(key)
                .is_some()
        })?;
        let button = self
            .button(
                format!("copy-{index}"),
                "",
                Action::Go(Destination::Copy(search::cli(
                    context.game,
                    key,
                    veyveytool_core::action::template_value(command),
                ))),
                true,
                cx,
            )
            .ghost()
            .xsmall()
            .icon(icon("terminal").size(px(16.)))
            // Hidden until hover, so keep it out of the Tab order;
            // the palette's > commands cover keyboard use.
            .tab_stop(false)
            .accessibility_label(format!("Copy {name} CLI command"))
            .tooltip("Copy CLI command");
        // Secondary: only shown while the row is hovered.
        // A zero-width anchor keeps the hidden button from taking
        // label space; the button floats just after the name.
        Some(
            div().relative().w(px(0.)).h(px(0.)).flex_shrink_0().child(
                div()
                    .absolute()
                    .left(px(-4.))
                    .top(px(-10.))
                    .opacity(0.)
                    .group_hover("control-row", |s| s.opacity(1.))
                    .child(button),
            ),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn control_row(
        &mut self,
        context: FeatureContext,
        index: usize,
        command: &Command,
        value: &str,
        draft: String,
        ready: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let name = command.to_string();
        let copy = self.control_copy_button(context, index, command, &name, cx);
        let mut control = div()
            .group("control-row")
            .relative()
            .flex_shrink_0()
            .min_h(px(ROW_HEIGHT))
            .py(px(6.))
            .flex()
            .flex_col()
            .justify_center()
            .border_b_1()
            .border_color(rgb(DIVIDER));
        if let Some(color) = self.landing_color(context, Some(index)) {
            control = control.child(
                div()
                    .absolute()
                    .inset_0()
                    .border_2()
                    .rounded_md()
                    .border_color(color),
            );
        }
        // Every row reads the same way: name [copy] … control.
        let title = row()
            .flex_1()
            .min_w(px(72.))
            .gap_2()
            .child(label(name.clone()).truncate())
            .children(copy);
        if matches!(command, Command::Toggle(_)) {
            let action = Action::Control(context, index, false);
            return control.child(
                row().gap_2().child(title).child(
                    Switch::new(SharedString::from(format!("toggle-{index}")))
                        .small()
                        .accessibility_label(name)
                        .checked(value == "On")
                        .disabled(!ready)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.action(action.clone(), window, cx)
                        })),
                ),
            );
        }
        let dirty = !draft.trim().is_empty();
        let input = self
            .input(
                context,
                Field::Control(index),
                draft,
                veyveytool_core::connection::input_label(command),
                window,
                cx,
            )
            .disabled(!ready);
        // The live value doubles as the placeholder, so the field shows
        // what is in game until you type a replacement.
        let hint: SharedString = if value.is_empty() {
            veyveytool_core::connection::input_label(command).into()
        } else {
            value.to_owned().into()
        };
        let key = self.field_key(context, Field::Control(index), window);
        if let Some(entry) = self.ui.inputs.get_mut(&key)
            && entry.placeholder != hint
        {
            entry.placeholder = hint.clone();
            entry
                .state
                .update(cx, |state, cx| state.set_placeholder(hint, window, cx));
        }
        let stat = matches!(command, Command::Stat(_));
        let step = |this: &Self, id: String, glyph: &'static str, amount: i32, what: &str| {
            this.button(id, "", Action::Increment(context, index, amount), ready, cx)
                .small()
                .icon(icon(glyph).size(px(14.)))
                .accessibility_label(format!("{what} {name}"))
        };
        // Enter applies; once there is a draft a check button appears
        // inside the field, so the row never reserves or shifts space.
        let input =
            input
                .small()
                .when(stat, |input| input.text_center())
                .when(dirty && ready, |input| {
                    input.suffix(
                        self.button(
                            format!("apply-{index}"),
                            "",
                            Action::Control(context, index, false),
                            true,
                            cx,
                        )
                        .ghost()
                        .xsmall()
                        .icon(
                            icon("check")
                                .size(px(14.))
                                .text_color(rgb(self.ui.appearance.accent())),
                        )
                        .accessibility_label(format!("Apply {name}"))
                        .tooltip("Apply · Enter"),
                    )
                });
        let mut line = row()
            .ml_auto()
            .gap_1()
            .when(stat, |s| s.flex_shrink_0())
            .when(!stat, |s| s.flex_1().min_w(px(120.)).max_w(px(340.)))
            .when(stat, |s| {
                s.child(step(self, format!("dec-{index}"), "remove", -1, "Decrease"))
            })
            .child(
                div()
                    .when(stat, |s| s.w(px(72.)))
                    .when(!stat, |s| s.flex_1().min_w(px(80.)))
                    .child(input),
            )
            .when(stat, |s| {
                s.child(step(self, format!("inc-{index}"), "add", 1, "Increase"))
            });
        if matches!(command, Command::Option(_)) && (dirty || !value.eq_ignore_ascii_case("off")) {
            line = line.child(
                self.button(
                    format!("off-{index}"),
                    "Off",
                    Action::Control(context, index, true),
                    ready,
                    cx,
                )
                .small(),
            );
        }
        control.child(
            row()
                .flex_wrap()
                .gap_x_3()
                .gap_y_1()
                .child(title)
                .child(line),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn append_controls_extras(
        &mut self,
        mut content: Div,
        context: FeatureContext,
        kind: ControlPane,
        filter: &str,
        ready: bool,
        count: &mut usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if kind == ControlPane::Stats
            && context.section == Section::Player
            && context.game == Game::DarkSouls2
            && filter.is_empty()
        {
            let choices = (0u8..)
                .map_while(|v| {
                    veyveytool_core::game::darksouls2::covenant::CovenantKind::try_from(v).ok()
                })
                .map(|v| v.to_string())
                .collect();
            content = content.child(
                column().gap_2().py_2().child(label("Covenant")).child(
                    self.select(
                        (context, Selection::Covenant),
                        choices,
                        self.snapshot.covenant.map(usize::from),
                        "Choose covenant",
                        window,
                        cx,
                    )
                    .disabled(!ready),
                ),
            );
            *count += 1;
        }
        if *count == 0 {
            content = content.child(if filter.is_empty() {
                muted("No controls in this pane.").into_any_element()
            } else {
                self.no_matches(context, Field::Filter, cx)
            });
        }
        if context.game == Game::DarkSouls1
            && context.section == Section::Events
            && kind == ControlPane::Actions
        {
            let event_id = self.workspace.ensure(context).event_id.clone();
            content = content
                .child(label("Event flag ID"))
                .child(self.input(
                    context,
                    Field::EventId,
                    event_id,
                    "Unsigned event ID",
                    window,
                    cx,
                ))
                .child(
                    row()
                        .flex_wrap()
                        .gap_2()
                        .child(self.button(
                            "event-read",
                            "Read flag",
                            Action::EventRead(context),
                            ready,
                            cx,
                        ))
                        .child(self.button(
                            "event-set",
                            "Set ON",
                            Action::EventWrite(context, true),
                            ready,
                            cx,
                        ))
                        .child(self.button(
                            "event-clear",
                            "Set OFF",
                            Action::EventWrite(context, false),
                            ready,
                            cx,
                        )),
                );
            if let Some((id, value)) = self.snapshot.ds1_event {
                content = content.child(muted(format!(
                    "Flag {id}: {}",
                    if value { "ON" } else { "OFF" }
                )));
            }
        }
        if context.game == Game::DarkSouls1 && context.section == Section::Player {
            if kind == ControlPane::Stats
                && let Some(level) = self.snapshot.ds1_soul_level
            {
                content = content.child(muted(format!("Soul level: {level}")));
            }
            if kind == ControlPane::Actions
                && let Some(position) = self.snapshot.ds1_position
            {
                content = content.child(muted(format_ds1_position(
                    position.coords,
                    position.angle,
                    position.block,
                )));
            }
        }
        content
    }

    pub(super) fn browser_list(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let feature = self.workspace.ensure(context);
        let matched = feature.matched.clone();
        let selected = feature.selected;
        let categories = feature.categories.clone();
        let category = feature
            .category
            .as_ref()
            .and_then(|value| categories.iter().position(|v| v == value));
        let count = matched.len();
        let mut content = column().size_full().gap_2().p_2();
        if !categories.is_empty() {
            content = content.child(
                self.select(
                    (context, Selection::Category),
                    categories,
                    category,
                    "All categories",
                    window,
                    cx,
                )
                .cleanable(true),
            );
        }
        let entity = cx.entity();
        let selected_bg = rgba((self.ui.appearance.accent() << 8) | 0x24);
        let accent = rgb(self.ui.appearance.accent());
        let list_scroll = self
            .ui
            .lists
            .entry(format!("{context:?}"))
            .or_default()
            .clone();
        let list = uniform_list(
            SharedString::from(format!("library-{context:?}")),
            count,
            cx.processor(
                move |this,
                      range: std::ops::Range<usize>,
                      _: &mut Window,
                      _cx: &mut Context<Self>| {
                    let feature = this.workspace.ensure(context);
                    range
                        .filter_map(|row| {
                            matched.get(row).map(|index| {
                                (
                                    *index,
                                    feature.entries[*index].name.clone(),
                                    feature.entries[*index].detail.clone(),
                                )
                            })
                        })
                        .map(|(index, name, detail)| {
                            let entity = entity.clone();
                            div()
                                .id(("entry", index))
                                .w_full()
                                .role(Role::ListBoxOption)
                                .aria_label(name.clone())
                                .aria_description(detail.clone())
                                .aria_selected(selected == Some(index))
                                .h(px(48.))
                                .px_2()
                                .flex()
                                .flex_col()
                                .justify_center()
                                .rounded_md()
                                .when(selected == Some(index), |s| s.bg(selected_bg))
                                .hover(|s| s.bg(rgb(HOVER)))
                                .cursor_pointer()
                                .on_click(move |_, window, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.action(Action::Select(context, index), window, cx)
                                    })
                                })
                                .child(
                                    label(name)
                                        .truncate()
                                        .when(selected == Some(index), |s| s.text_color(accent)),
                                )
                                .child(muted(detail).truncate())
                                .into_any_element()
                        })
                        .collect()
                },
            ),
        )
        .track_scroll(&list_scroll)
        .h_full();
        content
            .child(if count == 0 {
                self.no_matches(context, Field::Filter, cx)
            } else {
                muted(format!(
                    "{count} result{}",
                    if count == 1 { "" } else { "s" }
                ))
                .px_2()
                .into_any_element()
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .vertical_scrollbar(&list_scroll),
            )
            .into_any_element()
    }

    pub(super) fn browser_detail(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let feature = self.workspace.ensure(context);
        let Some(index) = feature.selected else {
            return column()
                .p_3()
                .child(label("Select an entry").font_weight(FontWeight::MEDIUM))
                .into_any_element();
        };
        let Some(entry) = feature.entries.get(index) else {
            return muted("Choose a valid entry.").into_any_element();
        };
        let library = feature.library;
        let name = entry.name.clone();
        let route_hint = (context.game == Game::DarkSouls1 && library == Library::Bosses)
            .then(|| ds1_boss_route_hint(&name));
        let detail = entry.detail.clone();
        let mut view = column()
            .p_3()
            .gap_3()
            .child(
                label(name)
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(muted(detail));
        let disabled_reason = self.browser_disabled_reason(context);
        let ready = disabled_reason.is_none();
        if context.game == Game::DarkSouls1 && library == Library::Categories {
            let progress = &self.snapshot.spawn_progress;
            view = view
                .child(muted(format!(
                    "Spawned {} / {}{}",
                    progress.done,
                    progress.total,
                    if progress.running { " · running" } else { "" }
                )))
                .child(self.button(
                    "cancel-spawn",
                    "Cancel spawning",
                    Action::CancelSpawn,
                    progress.running,
                    cx,
                ));
        }
        if matches!(library, Library::Items | Library::Categories) {
            view = self
                .append_browser_spawn_controls(view, context, library, index, ready, window, cx);
        } else {
            view = view.child(self.browser_travel_actions(context, library, ready, route_hint, cx));
        }
        if let Some(reason) = disabled_reason {
            view = view.child(muted(reason));
        }
        let scroll = self
            .ui
            .scrolls
            .entry(format!("details-{context:?}"))
            .or_default()
            .clone();
        div()
            .id("browser-details")
            .track_scroll(&scroll)
            .vertical_scrollbar(&scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(view)
            .into_any_element()
    }

    fn browser_disabled_reason(&self, context: FeatureContext) -> Option<&'static str> {
        if self.practice.pending.is_some() {
            Some("Working… wait for the current action to finish.")
        } else if self.snapshot.connection.is_none() || self.snapshot.game != Some(context.game) {
            Some("Attach to this game to use its actions.")
        } else if context.game == Game::DarkSouls1 && !self.snapshot.player_loaded {
            Some("Load a character first.")
        } else if context.game == Game::DarkSouls1 && !self.snapshot.ds1_ready {
            Some("Wait for the game to finish loading.")
        } else {
            None
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn append_browser_spawn_controls(
        &mut self,
        mut view: Div,
        context: FeatureContext,
        library: Library,
        index: usize,
        ready: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let feature = self.workspace.ensure(context);
        let quantity = feature.quantity.clone();
        let upgrade = feature.upgrade.clone();
        let modifier = feature.modifier;
        let affinity = feature.affinity;
        let mut spawn_hint = None;
        if let Ok(options) = library::options(context.game, library, index, modifier) {
            if library == Library::Categories {
                spawn_hint = options.hint;
            } else if let Some(limits) = options.hint {
                view = view.child(muted(limits));
            }
            if options.quantity {
                view = view.child(column().gap_2().child(muted("Quantity")).child(self.input(
                    context,
                    Field::Quantity,
                    quantity,
                    "1",
                    window,
                    cx,
                )));
            }
            if options.upgrade {
                view = view.child(column().gap_2().child(muted("Upgrade")).child(self.input(
                    context,
                    Field::Upgrade,
                    upgrade,
                    "0",
                    window,
                    cx,
                )));
            }
            if !options.modifiers.is_empty() {
                view = view.child(column().gap_2().child(muted(options.modifier_label)).child(
                    self.select(
                        (context, Selection::Modifier),
                        options.modifiers.into_iter().map(|c| c.label).collect(),
                        modifier,
                        options.modifier_label,
                        window,
                        cx,
                    ),
                ));
            }
            if !options.affinities.is_empty() {
                view = view.child(column().gap_2().child(muted("Affinity")).child(self.select(
                    (context, Selection::Affinity),
                    options.affinities.into_iter().map(|c| c.label).collect(),
                    affinity,
                    "Affinity",
                    window,
                    cx,
                )));
            }
        }
        if let Some(id) = startup_item(context.game, library, index) {
            use veyveytool_core::startup_spawn::{Change, noun};
            let entry = self.snapshot.startup_spawn.get(context.game);
            let checked = entry.active() == Some(id);
            let text = format!("Spawn this {} on new game", noun(context.game));
            // Unchecking switches the spawn off; checking picks this item.
            let action = Action::StartupSpawn(
                context.game,
                if checked {
                    Change::Enabled(false)
                } else {
                    Change::Item(id)
                },
            );
            view = view.child(
                row()
                    .min_h(px(ROW_HEIGHT))
                    .gap_2()
                    .child(label(text.clone()).flex_1())
                    .child(
                        Switch::new("startup-spawn-item")
                            .small()
                            .accessibility_label(text)
                            .checked(checked)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.action(action.clone(), window, cx)
                            })),
                    ),
            );
        }
        view.child(
            self.button(
                "spawn",
                "Spawn",
                Action::RunLibrary(context, library::Operation::Spawn),
                ready,
                cx,
            )
            .primary()
            .when_some(spawn_hint, |s, hint| s.tooltip(hint)),
        )
    }

    fn browser_travel_actions(
        &self,
        context: FeatureContext,
        library: Library,
        ready: bool,
        route_hint: Option<&'static str>,
        cx: &Context<Self>,
    ) -> Div {
        let mut actions = row().flex_wrap().gap_2().child(
            self.button(
                "warp",
                "Warp",
                Action::RunLibrary(context, library::Operation::Warp),
                ready,
                cx,
            )
            .primary()
            .when_some(route_hint, |s, hint| s.tooltip(hint)),
        );
        for (name, operation) in library::travel_actions(context.game, library) {
            actions = actions.child(self.button(
                format!("travel-{name}"),
                if *operation == library::Operation::UnlockAll
                    && self.practice.confirm_progression == Some((context, library))
                {
                    format!("Confirm {}?", name.to_lowercase())
                } else {
                    (*name).into()
                },
                Action::RunLibrary(context, *operation),
                ready,
                cx,
            ));
        }
        actions
    }

    /// The startup spawn switch for one game: the label names the chosen
    /// item, the hover button copies the CLI command, and the switch is the
    /// one place that turns the spawn on or off.
    /// In a list that has dividers of its own if not `divided`.
    pub(in crate::app) fn startup_spawn_row(
        &self,
        game: Game,
        divided: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        use veyveytool_core::startup_spawn::{self as startup, Change};
        let entry = self.snapshot.startup_spawn.get(game);
        let noun = startup::a_noun(game);
        let reason = startup::unsupported_reason(game);
        let text = match entry.item.and_then(|id| startup::item_name(game, id)) {
            Some(name) => format!("Spawn {name} on new game"),
            None => format!("Spawn {noun} on new game"),
        };
        let hint = match (&reason, entry.item) {
            (Some(reason), _) => Some(reason.clone()),
            (None, None) => Some(format!(
                "Choose {noun} in Items, then switch on its new-game spawn"
            )),
            (None, Some(_)) => None,
        };
        // A spawn that is on can always be switched off, even where it could
        // no longer fire; switching on needs an item and a new-game signal.
        let can_toggle = entry.enabled || (reason.is_none() && entry.item.is_some());
        let unavailable = reason.is_some();
        let action = Action::StartupSpawn(game, Change::Enabled(!entry.enabled));
        let copy = self
            .button(
                format!(
                    "startup-spawn-copy-{}",
                    veyveytool_core::route::game_id(game)
                ),
                "",
                Action::Go(Destination::Copy(search::cli(
                    game,
                    startup::COMMAND,
                    Some(if entry.enabled { "off" } else { "on" }),
                ))),
                true,
                cx,
            )
            .ghost()
            .xsmall()
            .icon(icon("terminal").size(px(16.)))
            .tab_stop(false)
            .accessibility_label(format!("Copy {text} CLI command"))
            .tooltip("Copy CLI command");
        let switch = Switch::new(SharedString::from(format!(
            "startup-spawn-{}",
            veyveytool_core::route::game_id(game)
        )))
        .small()
        .accessibility_label(text.clone())
        .tooltip(hint.unwrap_or_else(|| "Spawns once when a new character first loads. Stays enabled across restarts until switched off. Choose the item in Practice → Items.".into()))
        .checked(entry.enabled)
        .disabled(!can_toggle)
        .on_click(cx.listener(move |this, _, window, cx| this.action(action.clone(), window, cx)));
        column()
            .group("control-row")
            .justify_center()
            .when(divided, |row| {
                row.min_h(px(ROW_HEIGHT))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
            })
            .child(
                row()
                    .gap_2()
                    .child(
                        row()
                            .flex_1()
                            .min_w(px(72.))
                            .gap_2()
                            .child(label(text).truncate())
                            .child(
                                div()
                                    .opacity(0.)
                                    .group_hover("control-row", |s| s.opacity(1.))
                                    .child(copy),
                            ),
                    )
                    .child(switch),
            )
            .when(unavailable, |s| {
                s.child(muted("Startup spawn unavailable").text_size(px(12.)))
            })
    }

    pub(super) fn tools_view(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let utility = veyveytool_core::utility::Utility::new(context.game);
        let mut view = column().gap_2().px_3().py_1();
        for (group, options) in utility.groups.into_iter().enumerate() {
            let selected = self
                .ui
                .tools
                .get(&format!("{:?}-{group}", context.game))
                .copied();
            view = view.child(
                row()
                    .min_h(px(ROW_HEIGHT))
                    .flex_wrap()
                    .gap_x_3()
                    .gap_y_1()
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
                    .child(label(options.tool.label()).flex_1().min_w(px(64.)))
                    .child(
                        row()
                            .flex_1()
                            .min_w(px(176.))
                            .max_w(px(340.))
                            .gap_1()
                            .child(div().flex_1().min_w(px(96.)).child(self.select(
                                (context, Selection::Tool(group)),
                                options.choices.into_iter().map(|c| c.1).collect(),
                                selected,
                                options.tool.label(),
                                window,
                                cx,
                            )))
                            .child(self.button(
                                format!("tool-{group}"),
                                "Open",
                                Action::Tool(options.tool, selected.unwrap_or(0)),
                                self.ready()
                                    && self.snapshot.game == Some(context.game)
                                    && selected.is_some(),
                                cx,
                            )),
                    ),
            );
        }
        if context.game == Game::EldenRing {
            use veyveytool_core::game::eldenring::flask::Action as Flask;
            let ready = self.ready()
                && self.snapshot.game == Some(context.game)
                && self.snapshot.player_loaded;
            let mut flasks = row().flex_wrap().gap_1();
            for (action, text, tip) in [
                (
                    Flask::Upgrade,
                    "Upgrade",
                    "Use a Sacred Tear to restore more HP and FP",
                ),
                (
                    Flask::AddCharge,
                    "Add charge",
                    "Use Golden Seeds to add a Crimson charge",
                ),
                (
                    Flask::Allot,
                    "Allot",
                    "Split charges between Crimson and Cerulean flasks in game",
                ),
            ] {
                flasks = flasks.child(
                    self.button(
                        format!("flask-{action:?}"),
                        text,
                        Action::ErFlask(action),
                        ready,
                        cx,
                    )
                    .tooltip(tip),
                );
            }
            view = view.child(
                row()
                    .min_h(px(ROW_HEIGHT))
                    .flex_wrap()
                    .gap_2()
                    .child(label("Flasks").flex_1().min_w(px(64.)))
                    .child(flasks),
            );
        }
        if veyveytool_core::startup_spawn::unsupported_reason(context.game).is_none()
            || self.snapshot.startup_spawn.get(context.game).enabled
        {
            view = view.child(muted("Startup spawn").text_size(px(12.)).pt_3());
            view = view.child(self.startup_spawn_row(context.game, true, cx));
        }
        if context.game == Game::DarkSouls1 {
            use veyveytool_core::ds1_practice::{Action as Practice, Meter, Preference};
            let settings = self.snapshot.ds1_settings.clone();
            view = view.child(self.skin_rows(context, window, cx));
            if self.snapshot.ds1_temporal_aa == Some(true) {
                view = view.child(muted("Temporal AA enabled").id("temporal-aa-status").tooltip(|window, cx| {
                    gpui::component::tooltip::Tooltip::new("Temporal AA can hide debug drawing. Change AA in the game's graphics settings if needed.").build(window, cx)
                }));
            }
            view = view.child(muted("Practice preferences").text_size(px(12.)).pt_3());
            for preference in Preference::ALL
                .into_iter()
                .chain(Meter::ALL.map(Preference::Meter))
            {
                let action = Action::Ds1Practice(Practice::Toggle(preference));
                view = view.child(
                    row()
                        .min_h(px(ROW_HEIGHT))
                        .gap_2()
                        .border_b_1()
                        .border_color(rgb(DIVIDER))
                        .child(label(preference.label()).flex_1())
                        .child(
                            Switch::new(SharedString::from(format!("practice-{preference:?}")))
                                .small()
                                .accessibility_label(preference.label())
                                .tooltip(match preference {
                                    Preference::HealOverTime => {
                                        "Healing: 3.3% max HP every 64 ms. Reapplied after load."
                                    }
                                    _ => "Enabled flags are reapplied after load",
                                })
                                .checked(preference.enabled(&settings))
                                .disabled(self.snapshot.game != Some(context.game))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.action(action.clone(), window, cx)
                                })),
                        ),
                );
            }
            view = view
                .child(self.button(
                    "ds1-shortcut-settings",
                    "Configure global shortcuts and Niri windows",
                    Action::Go(Destination::Settings("DS1 shortcuts")),
                    true,
                    cx,
                ))
                .child(self.button(
                    "speed-toggle",
                    "Toggle desired animation speed",
                    Action::Ds1Practice(Practice::ToggleSpeed),
                    self.ready(),
                    cx,
                ))
                .child(
                    row()
                        .gap_2()
                        .child(self.button(
                            "speed-down",
                            "Speed −0.25",
                            Action::Ds1Practice(Practice::AdjustSpeed(false)),
                            self.ready(),
                            cx,
                        ))
                        .child(self.button(
                            "speed-up",
                            "Speed +0.25",
                            Action::Ds1Practice(Practice::AdjustSpeed(true)),
                            self.ready(),
                            cx,
                        )),
                );
        }
        div()
            .id("tools-scroll")
            .flex_1()
            .overflow_y_scroll()
            .child(view)
            .into_any_element()
    }
}

fn control_visible(kind: ControlPane, command: &Command) -> bool {
    match kind {
        ControlPane::Modifiers => matches!(command, Command::Toggle(_)),
        ControlPane::Stats => matches!(command, Command::Stat(_)),
        ControlPane::Actions => !matches!(command, Command::Toggle(_) | Command::Stat(_)),
        _ => false,
    }
}

fn format_ds1_position(coords: [f32; 3], angle: f32, block: u32) -> String {
    let map = block.to_be_bytes();
    let map_name = veyveytool_names::map_bytes(veyveytool_names::Game::DarkSoulsRemastered, map)
        .unwrap_or_else(|| format!("m{:02}_{:02}_{:02}_{:02}", map[0], map[1], map[2], map[3]));
    format!(
        "Position: {:.2}, {:.2}, {:.2} · Angle {:.2} · {map_name}",
        coords[0], coords[1], coords[2], angle,
    )
}

fn ds1_boss_route_hint(name: &str) -> &'static str {
    match name {
        "Asylum Demon" => {
            "Arrives on the upper balcony. Drop into the room and let the encounter begin."
        }
        "Sif" => {
            "Arrives on the bridge, about 43 m before the fog. Cross into the arena; the first encounter also needs the sword cutscene trigger."
        }
        "Stray Demon" => {
            "Arrives upstairs. The return-state floor collapse and drop into the basement are still required."
        }
        "Four Kings" => {
            "Equip Covenant of Artorias before dropping into the Abyss. The shared boss health must be depleted; killing one King is not a full clear."
        }
        "Ornstein and Smough" => {
            "Defeat one boss, wait for the super phase, then defeat the remaining active boss."
        }
        "Bed of Chaos" => {
            "This is a multipart fight. Break both branches and reach the core; destroying an appendage is not a full clear."
        }
        "Seath" => {
            "Enter the Crystal Cave encounter and destroy the immortality crystal before attacking Seath."
        }
        "Kalameet" => {
            "Arrives in the valley. Use the Kalameet setup shortcut and enter the grounded-fight trigger."
        }
        "Gwyn" => {
            "Enter the fog and defeat Gwyn. After his death, wait for the bonfire, then interact with it to complete the ending."
        }
        _ => {
            "Boss warps are approaches. Enter the fog or battle trigger, and wait for the full death sequence before leaving."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ds1_boss_route_hint, format_ds1_position};

    #[test]
    fn ds1_boss_route_hint_specializes_known_bosses_and_falls_back() {
        assert!(ds1_boss_route_hint("Four Kings").contains("Covenant of Artorias"));
        assert!(ds1_boss_route_hint("Gwyn").contains("bonfire"));
        assert!(ds1_boss_route_hint("Taurus Demon").starts_with("Boss warps are approaches."));
    }

    #[test]
    fn format_ds1_position_falls_back_to_map_code_for_unknown_block() {
        let block = u32::from_be_bytes([99, 1, 2, 3]);
        assert_eq!(
            format_ds1_position([1.5, -2.25, 3.0], 0.75, block),
            "Position: 1.50, -2.25, 3.00 · Angle 0.75 · m99_01_02_03"
        );
    }
}
