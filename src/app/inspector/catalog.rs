use super::*;

impl Desktop {
    pub(super) fn inspector_title(&self, context: FeatureContext) -> Option<Title> {
        let title = title_of(context.game)?;
        self.inspector
            .installations
            .config
            .active
            .get(title.short())
            .copied()
            .or(Some(title))
    }

    pub(in crate::app) fn ensure_catalog(&mut self, title: Title, cx: &mut Context<Self>) {
        if self.inspector.catalogs.contains_key(&title) {
            return;
        }
        self.ensure_installations(cx);
        if !self.inspector.installations.ready {
            return;
        }
        let Some(install) = self.chosen_installation(title) else {
            let diagnostics = self.inspector.installations.found.diagnostics.join("\n");
            self.inspector.catalogs.insert(
                title,
                Load::Failed(format!(
                    "Choose the {} folder in Settings → Games.{}{}",
                    title.label(),
                    if diagnostics.is_empty() { "" } else { "\n" },
                    diagnostics
                )),
            );
            return;
        };
        self.inspector.catalogs.insert(title, Load::Loading);
        let generation = self.inspector.generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    veyveytool_inspector::validate(title, &install.root)?;
                    Catalog::open_as(title, &install.root)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.inspector.generation != generation {
                    return;
                }
                match result {
                    Ok(catalog) => {
                        let catalog = Arc::new(catalog);
                        if let Some(pending) = this.inspector.pending.take() {
                            // `c5320@3003`: the enemy, then an animation to play.
                            let (query, animation) = match pending.split_once('@') {
                                Some((q, a)) => (q.to_owned(), a.parse::<u64>().ok()),
                                None => (pending, None),
                            };
                            match catalog.find(&query) {
                                Some(enemy) => {
                                    let chr = enemy.id;
                                    this.inspector.catalogs.insert(title, Load::Ready(catalog));
                                    this.select_enemy(title, chr, cx);
                                    if let Some(id) = animation {
                                        this.inspector.animation = Some(id);
                                        this.inspector.playhead = 0.;
                                        this.inspector.playing =
                                            Some((std::time::Instant::now(), 0.));
                                    }
                                    cx.notify();
                                    return;
                                }
                                None => {
                                    this.feedback.status = format!("No enemy matches {query:?}")
                                }
                            }
                        }
                        this.inspector.catalogs.insert(title, Load::Ready(catalog));
                    }
                    Err(error) => {
                        this.inspector
                            .catalogs
                            .insert(title, Load::Failed(format!("{error:#}")));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn encounter_for_battle(&self, title: Title, battle: u32) -> Option<u32> {
        if let Some(data) = self.current(title)
            && data.enemy.battle_ids.contains(&battle)
        {
            return Some(data.enemy.id);
        }
        let Some(Load::Ready(catalog)) = self.inspector.catalogs.get(&title) else {
            return None;
        };
        catalog
            .enemies
            .iter()
            .find(|enemy| enemy.battle_ids.contains(&battle))
            .map(|enemy| enemy.id)
    }

    pub(super) fn select_model(&mut self, title: Title, chr: u32, cx: &mut Context<Self>) {
        let id = match self.inspector.catalogs.get(&title) {
            Some(Load::Ready(catalog)) => catalog.enemy(chr).map(|enemy| enemy.id),
            _ => None,
        };
        if let Some(id) = id {
            self.select_enemy(title, id, cx);
        }
    }

    pub(super) fn select_enemy(&mut self, title: Title, chr: u32, cx: &mut Context<Self>) {
        #[cfg(feature = "viewer3d")]
        {
            self.inspector.view3d.clear_export();
        }
        self.inspector.selected.insert(title, chr);
        self.inspector.sequence.clear();
        self.inspector.chain.clear();
        self.inspector.flow_geometry.clear();
        self.inspector.graph_views.clear();
        self.inspector.tree_geometry.clear();
        self.inspector.tree_cache = None;
        self.inspector.fight_cache = None;
        self.inspector.fights.clear();
        self.inspector.script = 0;
        self.inspector.function = None;
        self.inspector.tree_focus = None;
        self.inspector.animation = None;
        self.inspector.playing = None;
        self.inspector.playhead = 0.;
        self.inspector.note = None;
        self.ensure_enemy(title, chr, cx);
    }

    pub(in crate::app) fn ensure_enemy(&mut self, title: Title, chr: u32, cx: &mut Context<Self>) {
        if self.inspector.data.contains_key(&(title, chr)) {
            return;
        }
        let Some(Load::Ready(catalog)) = self.inspector.catalogs.get(&title) else {
            self.ensure_catalog(title, cx);
            return;
        };
        let catalog = catalog.clone();
        self.inspector.data.insert((title, chr), Load::Loading);
        let generation = self.inspector.generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { catalog.load_encounter(chr) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.inspector.generation != generation {
                    return;
                }
                this.inspector.data.insert(
                    (title, chr),
                    match result {
                        Ok(data) => Load::Ready(Arc::new(data)),
                        Err(error) => Load::Failed(format!("{error:#}")),
                    },
                );
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn current(&self, title: Title) -> Option<Arc<EnemyData>> {
        let chr = self.inspector.selected.get(&title)?;
        match self.inspector.data.get(&(title, *chr))? {
            Load::Ready(data) => Some(data.clone()),
            _ => None,
        }
    }

    #[cfg(feature = "viewer3d")]
    pub(in crate::app) fn ensure_catalog_for(&mut self, title: Title, cx: &mut Context<Self>) {
        self.ensure_catalog(title, cx);
    }

    #[cfg(feature = "viewer3d")]
    pub(in crate::app) fn inspector_catalog_arc(&self, title: Title) -> Option<Arc<Catalog>> {
        match self.inspector.catalogs.get(&title) {
            Some(Load::Ready(catalog)) => Some(catalog.clone()),
            _ => None,
        }
    }

    pub(super) fn ensure_pinned(&mut self, title: Title, cx: &mut Context<Self>) {
        if !self.inspector.pinned_loaded.insert(title) {
            return;
        }
        let game_id = title.short().to_owned();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    veyveytool_storage::global()
                        .and_then(|s| s.pinned_entities(&game_id))
                        .unwrap_or_default()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.inspector
                    .pinned
                    .entry(title)
                    .or_default()
                    .extend(loaded);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn enemies_view(
        &mut self,
        context: FeatureContext,
        title: Title,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let catalog = match self.inspector.catalogs.get(&title) {
            Some(Load::Ready(catalog)) => catalog.clone(),
            Some(Load::Failed(error)) => {
                let has_install = self.chosen_installation(title).is_some();
                let action_btn = if has_install {
                    self.button(
                        "inspector-reload",
                        "Retry",
                        Action::Inspector(InspectorAction::Reload(title)),
                        true,
                        cx,
                    )
                    .small()
                } else {
                    self.button(
                        "inspector-open-games",
                        "Open Games settings",
                        Action::SettingsPage(views::SettingsPage::Games),
                        true,
                        cx,
                    )
                    .small()
                };
                return column()
                    .p_3()
                    .gap_2()
                    .when(has_install, |col| {
                        col.child(self.installation_selector(title, cx))
                    })
                    .child(muted(error.clone()))
                    .child(action_btn)
                    .into_any_element();
            }
            _ => {
                return column()
                    .p_3()
                    .child(muted(format!("Reading {}…", title.label())))
                    .into_any_element();
            }
        };
        let filter = self.workspace.ensure(context).filter.to_lowercase();
        let selected = self.inspector.selected.get(&title).copied();
        let bosses_only = self.inspector.bosses_only;
        let pinned_set = self
            .inspector
            .pinned
            .get(&title)
            .cloned()
            .unwrap_or_default();

        let mut pinned_hits = Vec::new();
        let mut boss_hits = Vec::new();
        let mut enemy_hits = Vec::new();
        for hit in catalog.search(&filter) {
            let enemy = hit.enemy;
            let key = enemy.key();
            let is_pinned = pinned_set.contains(&key);
            if bosses_only
                && !is_pinned
                && ((!enemy.boss && filter.is_empty()) || !catalog.has_ai(enemy))
            {
                continue;
            }
            if is_pinned {
                pinned_hits.push((hit, key, true));
            } else if enemy.boss {
                boss_hits.push((hit, key, false));
            } else {
                enemy_hits.push((hit, key, false));
            }
        }
        let shown = pinned_hits.len() + boss_hits.len() + enemy_hits.len();
        let mut list = column();
        type GroupedHit<'a> = (veyveytool_inspector::SearchMatch<'a>, String, bool);
        let groups: [(&str, Vec<GroupedHit<'_>>); 3] = [
            ("Pinned", pinned_hits),
            ("Bosses", boss_hits),
            ("Enemies", enemy_hits),
        ];
        for (group_label, hits) in groups {
            if hits.is_empty() {
                continue;
            }
            list = list.child(
                row()
                    .flex_shrink_0()
                    .px_3()
                    .py_1()
                    .bg(rgb(SURFACE))
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
                    .child(
                        muted(group_label)
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(div().flex_1())
                    .child(muted(format!("{}", hits.len())).text_size(px(10.))),
            );
            for (hit, entity_key, is_pinned) in hits {
                let enemy = hit.enemy;
                let chr = enemy.id;
                let is_selected = selected == Some(chr);
                let notes = self
                    .inspector
                    .notes
                    .for_encounter(title.short(), enemy.chr, &entity_key)
                    .len();
                let name = hit.name;
                let duplicate_name = catalog
                    .enemies
                    .iter()
                    .filter(|other| other.names.contains(&name))
                    .count()
                    > 1;
                let hint = if duplicate_name {
                    enemy
                        .npc_param
                        .map(|npc| format!("NPC {npc}"))
                        .unwrap_or_else(|| enemy.model())
                } else {
                    String::new()
                };
                let accent = self.ui.appearance.accent();
                let pin_key = entity_key.clone();
                let pin_btn = div()
                    .id(SharedString::from(format!("pin-enemy-{group_label}-{chr}")))
                    .px_1()
                    .py_0p5()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(BORDER)))
                    .tooltip(move |window, cx| {
                        gpui::component::tooltip::Tooltip::new(if is_pinned {
                            "Unpin"
                        } else {
                            "Pin to top"
                        })
                        .build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.inspector_action(
                            InspectorAction::TogglePin(title, pin_key.clone()),
                            window,
                            cx,
                        );
                    }))
                    .child(icon("pin").size(px(12.)).text_color(if is_pinned {
                        rgb(accent)
                    } else {
                        rgb(0x6e6a78)
                    }));

                list = list.child(
                    div()
                        .id(SharedString::from(format!("enemy-{group_label}-{chr}")))
                        .flex_shrink_0()
                        .px_3()
                        .py_1p5()
                        .border_b_1()
                        .border_color(rgb(DIVIDER))
                        .when(is_selected, |s| {
                            s.bg(rgb(HOVER)).border_l_2().border_color(rgb(accent))
                        })
                        .hover(|s| s.bg(rgb(HOVER)))
                        .cursor_pointer()
                        .when(!catalog.has_ai(enemy), |d| {
                            d.opacity(0.55).tooltip(|window, cx| {
                                gpui::component::tooltip::Tooltip::new("No AI script")
                                    .build(window, cx)
                            })
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.inspector_action(InspectorAction::Select(title, chr), window, cx)
                        }))
                        .child(
                            row()
                                .gap_2()
                                .items_center()
                                .child(label(name).flex_1().truncate().text_size(px(13.)))
                                .when(duplicate_name, |r| r.child(muted(hint).text_size(px(10.))))
                                .when(enemy.boss, |r| {
                                    r.child(
                                        muted("boss").text_size(px(11.)).text_color(rgb(0xe5534b)),
                                    )
                                })
                                .when(notes > 0, |r| {
                                    r.child(muted(format!("{notes} ✎")).text_size(px(11.)))
                                })
                                .child(pin_btn),
                        )
                        .child(
                            muted(format!(
                                "{}{}{}",
                                enemy.model(),
                                enemy
                                    .npc_param
                                    .map(|npc| format!(" · NPC {npc}"))
                                    .unwrap_or_default(),
                                if enemy.battle_ids.is_empty() {
                                    String::new()
                                } else {
                                    format!(
                                        " · AI {}",
                                        enemy
                                            .battle_ids
                                            .iter()
                                            .map(u32::to_string)
                                            .collect::<Vec<_>>()
                                            .join(", ")
                                    )
                                }
                            ))
                            .text_size(px(10.))
                            .text_color(rgb(0x85818e)),
                        ),
                );
            }
        }
        if shown == 0 {
            list = list.child(
                div()
                    .p_3()
                    .child(self.no_matches(context, Field::Filter, cx)),
            );
        }
        let scroll = self
            .ui
            .scrolls
            .entry(format!("inspector-enemies-{title:?}"))
            .or_default()
            .clone();
        column()
            .size_full()
            .child(self.installation_selector(title, cx))
            .child(
                row()
                    .flex_shrink_0()
                    .gap_1()
                    .p_2()
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
                    .child(self.chip(
                        "bosses-only",
                        "Bosses",
                        InspectorAction::BossesOnly(true),
                        bosses_only,
                        cx,
                    ))
                    .child(self.chip(
                        "all-enemies",
                        "All",
                        InspectorAction::BossesOnly(false),
                        !bosses_only,
                        cx,
                    ))
                    .child(div().flex_1())
                    .child(muted(format!("{shown}")).text_size(px(11.))),
            )
            .child(
                div()
                    .id(SharedString::from(format!(
                        "inspector-enemy-list-{title:?}"
                    )))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .vertical_scrollbar(&scroll)
                    .child(list),
            )
            .into_any_element()
    }

    pub(super) fn placeholder(&self, title: Title) -> Option<AnyElement> {
        let chr = match self.inspector.selected.get(&title) {
            Some(chr) => *chr,
            None => {
                return Some(
                    column()
                        .p_4()
                        .child(muted("Pick a boss or enemy"))
                        .into_any_element(),
                );
            }
        };
        match self.inspector.data.get(&(title, chr)) {
            Some(Load::Ready(_)) => None,
            Some(Load::Failed(error)) => Some(
                column()
                    .p_4()
                    .child(muted(error.clone()))
                    .into_any_element(),
            ),
            _ => Some(
                column()
                    .p_4()
                    .child(muted("Loading encounter…"))
                    .into_any_element(),
            ),
        }
    }
}
