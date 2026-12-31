//! The library of a feature: its list, and what's done with the entry selected.
use super::*;
use veyveytool_core::{
    maps::{GameEdition, ProgressState, warp},
    workspace::ListRow,
};

#[derive(Clone, Copy)]
struct BrowserEntry {
    context: FeatureContext,
    library: Library,
    index: usize,
}

/// The startup spawn item id of an Items entry, when the game can spawn it on
/// new game.
fn startup_item(game: Game, library: Library, index: usize) -> Option<u32> {
    use veyveytool_core::game::darksouls1::resources::ITEMS;
    if library != Library::Items || !veyveytool_core::startup_spawn::supported(game) {
        return None;
    }
    let id = match game {
        Game::DarkSouls1 => ITEMS.get(index)?.id,
        _ => return None,
    };
    veyveytool_core::startup_spawn::item_name(game, id).map(|_| id)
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

impl Desktop {
    pub(super) fn browser_list(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let feature = self.workspace.ensure(context);
        let rows = feature.rows.clone();
        let found = feature.found;
        let folding = feature.can_fold().then(|| feature.is_all_folded());
        let categories = feature.categories.clone();
        let category = feature
            .category
            .as_ref()
            .and_then(|value| categories.iter().position(|v| v == value));
        // The heading or the choice above says it.
        let has_detail = !categories.is_empty() && !feature.is_grouped() && category.is_none();
        let results = (found > 0).then(|| {
            let results = if found == 1 { "result" } else { "results" };
            muted(format!("{found} {results}")).flex_shrink_0()
        });
        let categories = (!categories.is_empty()).then(|| {
            let select = self.select(
                (context, Selection::Category),
                categories,
                category,
                "All categories",
                window,
                cx,
            );
            div().flex_1().max_w(dp(320.)).child(select.cleanable(true))
        });
        let fold = folding.map(|is_all| {
            let (name, look) = match is_all {
                true => ("Unfold all", "chevron"),
                false => ("Fold all", "expand"),
            };
            let button = Button::new("library-fold")
                .ghost()
                .small()
                .icon(icon(look))
                .accessibility_label(name)
                .tooltip(name)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.workspace.ensure(context).fold_all(!is_all);
                    cx.notify();
                }));
            div().ml_auto().child(button)
        });
        // As far in as the title above it.
        let top = (row().px_3().gap_3().children(categories))
            .children(results)
            .children(fold);
        let list_scroll = self
            .ui
            .lists
            .entry(format!("{context:?}"))
            .or_default()
            .clone();
        let list = uniform_list(
            SharedString::from(format!("library-{context:?}")),
            rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let shown = rows.get(range).unwrap_or_default();
                (shown.iter())
                    .map(|line| match line {
                        ListRow::Category {
                            name,
                            count,
                            is_folded,
                        } => this.browser_category(context, name, *count, *is_folded, cx),
                        ListRow::Entry(index) => {
                            this.browser_entry(context, *index, has_detail, cx)
                        }
                    })
                    .collect()
            }),
        )
        .track_scroll(&list_scroll)
        .h_full();
        column()
            .size_full()
            .gap_2()
            .pt_1()
            .child(top)
            .children((found == 0).then(|| muted("No matches").px_3()))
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

    /// The heading of a category, which folds it.
    fn browser_category(
        &mut self,
        context: FeatureContext,
        name: &str,
        count: usize,
        is_folded: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let can_fold = self.workspace.ensure(context).can_fold();
        let title = if name.is_empty() { "Other" } else { name }.to_owned();
        let name = name.to_owned();
        row()
            .id(SharedString::from(format!("library-category-{name}")))
            .w_full()
            .h(dp(32.))
            .px_3()
            .gap_2()
            .role(if can_fold {
                Role::Button
            } else {
                Role::Heading
            })
            .aria_label(title.clone())
            .child(
                icon(if is_folded { "chevron" } else { "expand" })
                    .size(dp(14.))
                    .text_color(MUTED.rgb()),
            )
            .child(label(title).font_weight(FontWeight::SEMIBOLD).truncate())
            .child(muted(count.to_string()).text_size(dp(11.)))
            .when(can_fold, |s| {
                s.aria_expanded(!is_folded)
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(HOVER.rgb()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.workspace.ensure(context).fold(&name);
                        cx.notify();
                    }))
            })
            .into_any_element()
    }

    fn browser_entry(
        &mut self,
        context: FeatureContext,
        index: usize,
        has_detail: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let feature = self.workspace.ensure(context);
        let (library, is_selected) = (feature.library, feature.selected == Some(index));
        let is_grouped = feature.is_grouped();
        let Some(entry) = feature.entries.get(index) else {
            return div().into_any_element();
        };
        let (name, detail) = (entry.name.clone(), entry.detail.clone());
        let state = self.travel_state(context.game, library, index);
        div()
            .id(("entry", index))
            .w_full()
            .role(Role::ListBoxOption)
            .aria_label(name.clone())
            .aria_description(detail.clone())
            .aria_selected(is_selected)
            .h(dp(32.))
            .px_3()
            // Under the name of its category.
            .when(is_grouped, |s| s.pl(dp(34.)))
            .flex()
            .items_center()
            .gap_3()
            .rounded_md()
            .when(is_selected, |s| s.bg(ACCENT.alpha(0x24)))
            .hover(|s| s.bg(HOVER.rgb()))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.action(Action::Select(context, index), window, cx)
            }))
            .child(
                label(name)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(is_selected, |s| s.text_color(ACCENT.rgb())),
            )
            .when(has_detail, |s| {
                s.child(muted(detail).w(relative(0.36)).truncate())
            })
            .children(state.map(|state| {
                // The places left to do stand out.
                let done = map::is_done(Some(state));
                (muted(map::state_label(state)).flex_shrink_0().w(dp(56.)))
                    .when(!done, |s| s.text_color(TEXT.rgb()))
            }))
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
            return div().into_any_element();
        };
        let Some(entry) = feature.entries.get(index) else {
            return muted("Choose a valid entry.").into_any_element();
        };
        let library = feature.library;
        let name = entry.name.clone();
        let route_hint = (context.game == Game::DarkSouls1 && library == Library::Bosses)
            .then(|| ds1_boss_route_hint(&name));
        let detail = entry.detail.clone();
        let state = self.travel_state(context.game, library, index);
        let known = [
            Some(detail),
            state.map(|state| map::state_label(state).into()),
        ];
        let known: Vec<String> = (known.into_iter().flatten())
            .filter(|text| !text.is_empty())
            .collect();
        let mut view = column()
            .p_3()
            .gap_3()
            .child(
                label(name)
                    .text_size(dp(16.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .children((!known.is_empty()).then(|| muted(known.join(" · "))));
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
            let entry = BrowserEntry {
                context,
                library,
                index,
            };
            view = self.append_browser_spawn_controls(view, entry, ready, window, cx);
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

    /// Whether an entry of Travel is dead, lit or neither in the attached game.
    fn travel_state(&self, game: Game, library: Library, index: usize) -> Option<ProgressState> {
        let map = self.snapshot.map.as_ref()?;
        let edition = GameEdition::from(game);
        let ids = (map.game == edition).then(|| warp::listed_ids(edition, library))?;
        map.of_destination(ids.get(index)?)
    }

    fn browser_disabled_reason(&self, context: FeatureContext) -> Option<&'static str> {
        if self.is_working() {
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

    /// What an item is spawned with, and the button that does it.
    fn append_browser_spawn_controls(
        &mut self,
        mut view: Div,
        entry: BrowserEntry,
        ready: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let BrowserEntry {
            context,
            library,
            index,
        } = entry;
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
                    .min_h(dp(ROW_HEIGHT))
                    .gap_2()
                    .child(label(text.clone()).flex_1())
                    .child(
                        scale::switch("startup-spawn-item")
                            .accessibility_label(text)
                            .checked(checked)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.action(action.clone(), window, cx)
                            })),
                    ),
            );
        }
        let spawn = self
            .button(
                "spawn",
                "Spawn",
                Action::RunLibrary(context, library::Operation::Spawn),
                ready,
                cx,
            )
            .primary()
            .when_some(spawn_hint, |s, hint| s.tooltip(hint));
        view.child(row().child(spawn))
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
}

#[cfg(test)]
mod tests {
    use super::ds1_boss_route_hint;

    #[test]
    fn ds1_boss_route_hint_specializes_known_bosses_and_falls_back() {
        assert!(ds1_boss_route_hint("Four Kings").contains("Covenant of Artorias"));
        assert!(ds1_boss_route_hint("Gwyn").contains("bonfire"));
        assert!(ds1_boss_route_hint("Taurus Demon").starts_with("Boss warps are approaches."));
    }
}
