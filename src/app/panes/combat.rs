use super::*;

impl Desktop {
    pub(super) fn target_view(
        &mut self,
        context: FeatureContext,
        panel: TargetPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let target_scroll = self
            .ui
            .scrolls
            .entry(format!("target-{context:?}-{panel:?}"))
            .or_default()
            .clone();
        let content = |view: Div| {
            if matches!(context.game, Game::DarkSouls1 | Game::EldenRing) {
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id(SharedString::from(format!("target-{panel:?}")))
                            .h_full()
                            .overflow_y_scroll()
                            .track_scroll(&target_scroll)
                            .child(view),
                    )
                    .vertical_scrollbar(&target_scroll)
                    .into_any_element()
            } else {
                view.into_any_element()
            }
        };
        let mut view = column().gap_3().p_3();
        if context.game == Game::DarkSouls1 && panel == TargetPanel::Overview {
            view = view.child(self.button(
                "target-polling",
                if self.snapshot.ds1_settings.target_polling {
                    "Disable target options"
                } else {
                    "Enable target options"
                },
                Action::Ds1Practice(veyveytool_core::ds1_practice::Action::Toggle(
                    veyveytool_core::ds1_practice::Preference::TargetPolling,
                )),
                self.practice.pending.is_none() && self.snapshot.game == Some(context.game),
                cx,
            ));
        }
        if context.game == Game::DarkSouls1 && panel == TargetPanel::Activity {
            view = view.child(self.button(
                "repeat-act-off",
                "Stop repeating",
                Action::Ds1Practice(veyveytool_core::ds1_practice::Action::RepeatAct(None)),
                self.connected() && self.snapshot.game == Some(context.game),
                cx,
            ));
        }
        let target = if self.snapshot.game == Some(context.game) {
            self.snapshot.target.clone()
        } else {
            None
        };
        let Some(target) = target else {
            view = view.child(muted("No target"));
            if panel == TargetPanel::Activity {
                view = view.child(self.act_share(context, cx));
            }
            return content(view);
        };
        match panel {
            TargetPanel::Overview => {
                view = view.child(label(target.name.clone()).text_size(px(17.)));
                if context.game == Game::DarkSouls1 {
                    view = view.child(row().flex_wrap().gap_1().children(
                        [0, 25, 50, 75, 100].map(|percent| {
                            self.button(
                                format!("target-hp-{percent}"),
                                format!("{percent}%"),
                                Action::Ds1Practice(
                                    veyveytool_core::ds1_practice::Action::TargetHp(percent),
                                ),
                                self.ready(),
                                cx,
                            )
                        }),
                    ));
                }
                if let Some(health) = &target.health
                    && (context.game != Game::DarkSouls1
                        || self
                            .snapshot
                            .ds1_settings
                            .meters
                            .contains(&veyveytool_core::ds1_practice::Meter::Health))
                {
                    view = view.child(meter("Health", health, 0xf69ac0));
                }
                if let Some(distance) = target.distance {
                    view = view.child(muted(format!("Distance  {distance:.1}")));
                }
            }
            TargetPanel::Poise => {
                if let Some(poise) = &target.poise
                    && (context.game != Game::DarkSouls1
                        || self
                            .snapshot
                            .ds1_settings
                            .meters
                            .contains(&veyveytool_core::ds1_practice::Meter::Poise))
                {
                    view = view.child(meter("Poise", poise, 0xf6c785));
                }
                if let Some(posture) = &target.posture {
                    view = view.child(meter("Posture", posture, 0x9ccef8));
                }
                if let Some(timer) = target.timer {
                    view = view.child(muted(format!("Recovery  {timer:.2} s")));
                }
            }
            TargetPanel::Resistances if context.game != Game::DarkSouls1 => {
                for resistance in &target.resistances {
                    if resistance.immune {
                        view = view.child(muted(format!("{}  Immune", resistance.label)));
                    } else if let Some(gauge) = &resistance.gauge {
                        view = view.child(meter(resistance.label, gauge, 0x9ccef8));
                    }
                }
                if !target.defenses.is_empty() {
                    view = view.child(label("Damage taken").id("target-damage-taken").tooltip(
                        |window, cx| {
                            gpui::component::tooltip::Tooltip::new(
                                "Share of each hit type's damage this enemy takes",
                            )
                            .build(window, cx)
                        },
                    ));
                    for (name, value) in &target.defenses {
                        view = view.child(
                            row()
                                .min_h(px(ROW_HEIGHT))
                                .gap_2()
                                .border_b_1()
                                .border_color(rgb(DIVIDER))
                                .child(muted(*name).w(px(84.)))
                                .child(label(format!("{:.0}%", value * 100.))),
                        );
                    }
                }
                if !target.effects.is_empty() {
                    view = view.child(label(format!("Effects  {}", target.effects.len())));
                    for effect in &target.effects {
                        view = view.child(
                            row()
                                .min_h(px(ROW_HEIGHT))
                                .gap_2()
                                .border_b_1()
                                .border_color(rgb(DIVIDER))
                                .child(label(effect.id.to_string()).w(px(84.)))
                                .child(muted(match effect.time_left {
                                    Some(time) => format!("{time:.1} s"),
                                    None => "Lasting".into(),
                                })),
                        );
                    }
                }
            }
            TargetPanel::Resistances => {
                if self.snapshot.ds1_settings.resistance_overlay {
                    if self
                        .snapshot
                        .ds1_settings
                        .meters
                        .contains(&veyveytool_core::ds1_practice::Meter::Health)
                        && let Some(health) = &target.health
                    {
                        view = view.child(meter("Health", health, 0xf69ac0));
                    }
                    if self
                        .snapshot
                        .ds1_settings
                        .meters
                        .contains(&veyveytool_core::ds1_practice::Meter::Poise)
                    {
                        if let Some(poise) = &target.poise {
                            view = view.child(meter("Poise", poise, 0xf6c785));
                        }
                        if let Some(timer) = target.timer {
                            view = view.child(muted(format!("Recovery  {timer:.2} s")));
                        }
                    }
                    for resistance in &target.resistances {
                        if resistance
                            .kind
                            .is_some_and(|kind| !self.snapshot.ds1_settings.meters.contains(&kind))
                        {
                            continue;
                        }
                        if resistance.immune {
                            view = view.child(muted(format!("{}  Immune", resistance.label)));
                        } else if let Some(gauge) = &resistance.gauge {
                            view = view.child(meter(resistance.label, gauge, 0x9ccef8));
                        }
                    }
                } else {
                    view = view.child(
                        muted("Resistance meters disabled")
                            .id("resistance-meter-status")
                            .tooltip(|window, cx| {
                                gpui::component::tooltip::Tooltip::new(
                                    "Enable resistance meters in Utility",
                                )
                                .build(window, cx)
                            }),
                    );
                }
            }
            TargetPanel::Activity if context.game == Game::DarkSouls1 => {
                view = view.child(muted(if target.acts.is_empty() {
                    "This target has no exported AI acts."
                } else {
                    "Available AI acts"
                }));
                for act in &target.acts {
                    let Some(battle_id) = target.battle_id else {
                        continue;
                    };
                    let act = *act;
                    let enemy = battle_id.to_string();
                    if let Some(editor) = self.act_editor(context, &enemy, act, window, cx) {
                        view = view.child(editor);
                        continue;
                    }
                    let title = self
                        .act_name(context.game, &enemy, act)
                        .map(|name| format!("Act {act} · {name}"))
                        .unwrap_or_else(|| format!("Repeat Act {act}"));
                    #[cfg(feature = "inspector")]
                    let title = match self.inspector_attacks(battle_id, act, cx) {
                        Some(attacks) if !attacks.is_empty() => format!("{title} · {attacks}"),
                        _ => title,
                    };
                    #[cfg(feature = "inspector")]
                    let ai_link = self
                        .icon_button(
                            format!("act-ai-{act}"),
                            "flow",
                            "Open this act's AI, attacks and notes in Bosses & AI",
                            Action::Inspector(
                                super::super::inspector::InspectorAction::OpenBattle(
                                    battle_id,
                                    Some(act),
                                ),
                            ),
                            true,
                            cx,
                        )
                        .small();
                    view =
                        view.child(
                            row()
                                .w_full()
                                .flex_shrink_0()
                                .gap_1()
                                .child({
                                    div()
                            .id(SharedString::from(format!("act-row-{act}")))
                            .flex_1()
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, _, window, cx| {
                                    this.action(
                                        Action::EditAct(battle_id.to_string(), act),
                                        window,
                                        cx,
                                    );
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                self.button(
                                    format!("repeat-act-{act}"),
                                    title,
                                    Action::Ds1Practice(
                                        veyveytool_core::ds1_practice::Action::RepeatAct(Some(act)),
                                    ),
                                    self.ready(),
                                    cx,
                                )
                                .w_full()
                                .tooltip("Click to repeat · Right-click to name this Act")
                                .selected(target.repeating_act == Some(act)),
                            )
                                })
                                .children({
                                    #[cfg(feature = "inspector")]
                                    {
                                        Some(ai_link)
                                    }
                                    #[cfg(not(feature = "inspector"))]
                                    {
                                        None::<Button>
                                    }
                                }),
                        );
                }
            }
            TargetPanel::Activity => {
                #[cfg(feature = "inspector")]
                if let Some(title) = super::super::inspector::title_of(context.game) {
                    self.ensure_catalog(title, cx);
                }
                let enemy = veyveytool_core::acts::enemy_key(context.game, &target);
                let last = target
                    .last_act
                    .as_deref()
                    .and_then(|act| act.trim().parse::<u32>().ok());
                match last.and_then(|act| self.act_editor(context, &enemy, act, window, cx)) {
                    Some(editor) => view = view.child(editor),
                    None => {
                        let name = last
                            .and_then(|act| self.act_name(context.game, &enemy, act))
                            .map(|name| format!(" · {name}"))
                            .unwrap_or_default();
                        view = view.child(
                            row()
                                .min_h(px(ROW_HEIGHT))
                                .gap_2()
                                .border_b_1()
                                .border_color(rgb(DIVIDER))
                                .child(muted("Last act").w(px(84.)))
                                .child(
                                    label(format!(
                                        "{}{name}",
                                        target.last_act.as_deref().unwrap_or("—")
                                    ))
                                    .flex_1()
                                    .truncate(),
                                )
                                .children(last.map(|act| {
                                    self.button(
                                        "name-last-act",
                                        "Name",
                                        Action::EditAct(enemy.clone(), act),
                                        true,
                                        cx,
                                    )
                                    .small()
                                    .ghost()
                                    .tooltip("Name this act; names are saved per enemy")
                                })),
                        );
                    }
                }
                view = view.child(
                    row()
                        .min_h(px(ROW_HEIGHT))
                        .gap_2()
                        .border_b_1()
                        .border_color(rgb(DIVIDER))
                        .child(muted("Animation").w(px(84.)))
                        .child(label(target.animation.clone().unwrap_or("—".into())).truncate()),
                );
            }
        }
        if panel == TargetPanel::Activity {
            view = view.child(self.act_share(context, cx));
        }
        content(view)
    }

    /// Inline editor for an act name, shown while that act is being named.
    pub(in crate::app) fn act_editor(
        &mut self,
        context: FeatureContext,
        enemy: &str,
        act: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (_, _, draft) = self
            .acts
            .edit
            .clone()
            .filter(|(e, a, _)| *e == self.act_identity(context.game, enemy) && *a == act)?;
        Some(
            column()
                .flex_shrink_0()
                .gap_2()
                .p_3()
                .border_1()
                .border_color(rgb(self.ui.appearance.accent()))
                .rounded_md()
                .child(label(format!("Name act {act}")).font_weight(FontWeight::MEDIUM))
                .child(
                    self.input(
                        context,
                        Field::ActName,
                        draft,
                        "Act name (empty to reset)",
                        window,
                        cx,
                    )
                    .small()
                    .w_full(),
                )
                .child(
                    row()
                        .gap_2()
                        .child(
                            self.button(
                                format!("save-act-{act}"),
                                "Save",
                                Action::ConfirmAct,
                                true,
                                cx,
                            )
                            .small()
                            .primary(),
                        )
                        .child(
                            self.button(
                                format!("cancel-act-{act}"),
                                "Cancel",
                                Action::CancelAct,
                                true,
                                cx,
                            )
                            .small()
                            .ghost(),
                        ),
                )
                .into_any_element(),
        )
    }

    /// Import/export of act names as share codes, so friends can swap them.
    pub(super) fn act_share(&self, context: FeatureContext, cx: &Context<Self>) -> AnyElement {
        let count = self.acts.book.count(context.game);
        column()
            .flex_shrink_0()
            .gap_2()
            .pt_2()
            .child(
                row()
                    .gap_2()
                    .child(muted("Act names").flex_1())
                    .child(muted(format!("{count} saved")).text_size(px(12.))),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap_2()
                    .when(count > 0, |s| {
                        s.child(
                            self.button(
                                "export-acts",
                                "Copy share code",
                                Action::ExportActs(context.game),
                                count > 0,
                                cx,
                            )
                            .small()
                            .tooltip("Copy this game's act names to paste for a friend"),
                        )
                    })
                    .child(
                        self.button(
                            "import-acts",
                            "Paste from clipboard",
                            Action::ImportActs,
                            true,
                            cx,
                        )
                        .small()
                        .ghost()
                        .tooltip("Merge act names from a share code; yours are kept"),
                    ),
            )
            .into_any_element()
    }

    /// The player's active special effects, newest first, each removable.
    pub(super) fn effects_view(
        &mut self,
        context: FeatureContext,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let scroll = self
            .ui
            .scrolls
            .entry(format!("effects-{context:?}"))
            .or_default()
            .clone();
        let attached = self.snapshot.game == Some(context.game);
        let effects = &self.snapshot.player_effects;
        let mut view = column().px_3().py_1();
        if !attached || effects.is_empty() {
            view = view.child(muted(if attached {
                "No active effects."
            } else {
                "Attach to see your active effects."
            }));
        } else {
            view = view.child(muted(format!("{} active", effects.len())).py_1());
        }
        for (i, effect) in effects.iter().enumerate().filter(|_| attached) {
            view = view.child(
                row()
                    .min_h(px(ROW_HEIGHT))
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
                    .child(label(effect.id.to_string()).w(px(96.)))
                    .child(
                        muted(match effect.time_left {
                            Some(time) => format!("{time:.1} s"),
                            None => "Lasting".into(),
                        })
                        .flex_1(),
                    )
                    .child(
                        self.icon_button(
                            format!("remove-effect-{i}-{}", effect.id),
                            "close",
                            format!("Remove effect {}", effect.id),
                            Action::RemoveEffect(context, effect.id),
                            self.practice.pending.is_none(),
                            cx,
                        )
                        .xsmall(),
                    ),
            );
        }
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id(SharedString::from(format!("effects-{context:?}")))
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(view),
            )
            .vertical_scrollbar(&scroll)
            .into_any_element()
    }
}
