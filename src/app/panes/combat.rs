use super::*;

impl Desktop {
    pub(super) fn target_view(
        &mut self,
        context: FeatureContext,
        panel: TargetPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ensure_labels(cx);
        let target_scroll = self
            .ui
            .scrolls
            .entry(format!("target-{context:?}-{panel:?}"))
            .or_default()
            .clone();
        let content = |view: Div| {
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
                !self.is_working() && self.snapshot.game == Some(context.game),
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
            let view = self.measured(context, ControlPane::Target(panel), view);
            return content(view);
        };
        view = match panel {
            TargetPanel::Overview => self.target_overview(view, context, &target, cx),
            TargetPanel::Poise => self.target_poise(view, context, &target),
            TargetPanel::Resistances if context.game != Game::DarkSouls1 => {
                self.target_resistances_generic(view, context, &target, cx)
            }
            TargetPanel::Resistances => {
                let view = self.target_resistances_ds1(view, &target);
                self.target_effects(view, context, &target, cx)
            }
            TargetPanel::Activity if context.game == Game::DarkSouls1 => {
                self.target_activity_ds1(view, context, &target, window, cx)
            }
            TargetPanel::Activity => {
                self.target_activity_generic(view, context, &target, window, cx)
            }
        };
        if panel == TargetPanel::Activity {
            view = view.child(self.act_share(context, cx));
        }
        let view = self.measured(context, ControlPane::Target(panel), view);
        content(view)
    }

    fn target_overview(
        &self,
        mut view: Div,
        context: FeatureContext,
        target: &veyveytool_core::target::Target,
        cx: &Context<Self>,
    ) -> Div {
        view = view.child(label(target.name.clone()).text_size(dp(17.)));
        if context.game == Game::DarkSouls1 {
            view = view.child(row().flex_wrap().gap_1().children([0, 25, 50, 75, 100].map(
                |percent| {
                    self.button(
                        format!("target-hp-{percent}"),
                        format!("{percent}%"),
                        Action::Ds1Practice(veyveytool_core::ds1_practice::Action::TargetHp(
                            percent,
                        )),
                        self.ready(),
                        cx,
                    )
                },
            )));
        }
        if let Some(health) = &target.health
            && (context.game != Game::DarkSouls1
                || self
                    .snapshot
                    .ds1_settings
                    .meters
                    .contains(&veyveytool_core::ds1_practice::Meter::Health))
        {
            view = view.child(meter("Health", health, ACCENT.get()));
        }
        view = view.children(self.target_phases(&target.phases, cx));
        if let Some(distance) = target.distance {
            view = view.child(muted(format!("Distance  {distance:.1}")));
        }
        view
    }

    /// The phases of a boss, to put it into another one.
    pub(in crate::app) fn target_phases(
        &self,
        phases: &[veyveytool_core::target::Choice],
        cx: &Context<Self>,
    ) -> Option<Div> {
        let ready = self.ready();
        let buttons = row()
            .flex_wrap()
            .gap_1()
            .children(phases.iter().map(|phase| {
                let id = format!("target-phase-{}", phase.name);
                // Off, it would look like one that can't be chosen.
                let button = if phase.now {
                    Button::new(SharedString::from(id))
                        .label(phase.name)
                        .primary()
                } else {
                    let force = Action::ForcePhase(phase.name);
                    self.button(id, phase.name, force, ready && phase.can_force, cx)
                };
                button
                    .small()
                    .when(phase.on_hit, |button| {
                        button.tooltip("Begins with your next hit")
                    })
                    .when(phase.assumed, |button| button.tooltip("Not tested yet"))
            }));
        (!phases.is_empty()).then_some(buttons)
    }

    fn target_poise(
        &self,
        mut view: Div,
        context: FeatureContext,
        target: &veyveytool_core::target::Target,
    ) -> Div {
        if let Some(poise) = &target.poise
            && (context.game != Game::DarkSouls1
                || self
                    .snapshot
                    .ds1_settings
                    .meters
                    .contains(&veyveytool_core::ds1_practice::Meter::Poise))
        {
            view = view.child(meter("Poise", poise, WARNING.get()));
        }
        if let Some(posture) = &target.posture {
            view = view.child(meter("Posture", posture, INFO.get()));
        }
        if let Some(timer) = target.timer {
            view = view.child(muted(format!("Recovery  {timer:.2} s")));
        }
        view
    }

    fn target_resistances_generic(
        &self,
        mut view: Div,
        context: FeatureContext,
        target: &veyveytool_core::target::Target,
        cx: &Context<Self>,
    ) -> Div {
        for resistance in &target.resistances {
            if resistance.immune {
                view = view.child(muted(format!("{}  Immune", resistance.label)));
            } else if let Some(gauge) = &resistance.gauge {
                view = view.child(meter(resistance.label, gauge, INFO.get()));
            }
        }
        if !target.defenses.is_empty() {
            view = view.child(label("Damage taken").id("target-damage-taken").tooltip(
                |window, cx| {
                    crate::app::widgets::tip(
                        "Share of each hit type's damage this enemy takes",
                        window,
                        cx,
                    )
                },
            ));
            view = view.child(
                row()
                    .flex_wrap()
                    .gap_y_1()
                    .children(target.defenses.iter().map(|(name, value)| {
                        row()
                            .w_1_2()
                            .gap_2()
                            .child(muted(*name).w(dp(84.)))
                            .child(label(format!("{:.0}%", value * 100.)))
                    })),
            );
        }
        self.target_effects(view, context, target, cx)
    }

    fn target_effects(
        &self,
        mut view: Div,
        context: FeatureContext,
        target: &veyveytool_core::target::Target,
        cx: &Context<Self>,
    ) -> Div {
        if !target.effects.is_empty() {
            view = view.child(label(format!("Effects  {}", target.effects.len())));
            for effect in &target.effects {
                view = view.child(
                    row()
                        .gap_2()
                        .child(self.effect_name(
                            context.game,
                            i64::from(effect.id),
                            format!("target-effect-{}", effect.id),
                            cx,
                        ))
                        .child(muted(format_effect_time(effect.time_left))),
                );
            }
        }
        view
    }

    fn target_resistances_ds1(
        &self,
        mut view: Div,
        target: &veyveytool_core::target::Target,
    ) -> Div {
        if !self.snapshot.ds1_settings.resistance_overlay {
            return view.child(
                muted("Resistance meters disabled")
                    .id("resistance-meter-status")
                    .tooltip(|window, cx| {
                        crate::app::widgets::tip("Enable resistance meters in Utility", window, cx)
                    }),
            );
        }
        if self
            .snapshot
            .ds1_settings
            .meters
            .contains(&veyveytool_core::ds1_practice::Meter::Health)
            && let Some(health) = &target.health
        {
            view = view.child(meter("Health", health, ACCENT.get()));
        }
        if self
            .snapshot
            .ds1_settings
            .meters
            .contains(&veyveytool_core::ds1_practice::Meter::Poise)
        {
            if let Some(poise) = &target.poise {
                view = view.child(meter("Poise", poise, WARNING.get()));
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
                view = view.child(meter(resistance.label, gauge, INFO.get()));
            }
        }
        view
    }

    fn target_activity_ds1(
        &mut self,
        mut view: Div,
        context: FeatureContext,
        target: &veyveytool_core::target::Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        view = view.child(playing(target));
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
            let ai_link = self.inspector_title(context).map(|title| {
                self.icon_button(
                    format!("act-ai-{act}"),
                    "flow",
                    "Open this act's AI, attacks and notes in Bosses & AI",
                    Action::Inspector(
                        super::super::inspector::EncounterAction::OpenBattle(battle_id, Some(act))
                            .of(title),
                    ),
                    true,
                    cx,
                )
                .small()
            });
            view = view.child(
                row()
                    .w_full()
                    .flex_shrink_0()
                    .gap_1()
                    .child(
                        div()
                            .id(SharedString::from(format!("act-row-{act}")))
                            .flex_1()
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, _, window, cx| {
                                    this.action(
                                        Action::EditAct(context.game, battle_id.to_string(), act),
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
                            ),
                    )
                    .children({
                        #[cfg(feature = "inspector")]
                        {
                            ai_link
                        }
                        #[cfg(not(feature = "inspector"))]
                        {
                            None::<Button>
                        }
                    }),
            );
        }
        view
    }

    fn target_activity_generic(
        &mut self,
        mut view: Div,
        context: FeatureContext,
        target: &veyveytool_core::target::Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        #[cfg(feature = "inspector")]
        if let Some(title) = super::super::inspector::title_of(context.game) {
            self.ensure_catalog(title, cx);
        }
        let enemy = veyveytool_core::acts::enemy_key(context.game, target);
        let last = parse_act_number(target.last_act.as_deref());
        match last.and_then(|act| self.act_editor(context, &enemy, act, window, cx)) {
            Some(editor) => view = view.child(editor),
            None => {
                let name = last
                    .and_then(|act| self.act_name(context.game, &enemy, act))
                    .map(|name| format!(" · {name}"))
                    .unwrap_or_default();
                view = view.child(
                    row()
                        .gap_2()
                        .child(muted("Last act").w(dp(84.)))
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
                                Action::EditAct(context.game, enemy.clone(), act),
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
        view.child(playing(target))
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
        let (_, _, _, draft) = self.acts.edit.clone().filter(|(game, e, a, _)| {
            *game == context.game && *e == self.act_identity(context.game, enemy) && *a == act
        })?;
        Some(
            column()
                .flex_shrink_0()
                .gap_2()
                .p_3()
                .border_1()
                .border_color(ACCENT.rgb())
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
                    .child(muted(format!("{count} saved")).text_size(dp(12.))),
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

    /// The player's active special effects, each removable.
    pub(super) fn effects_view(
        &mut self,
        context: FeatureContext,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ensure_labels(cx);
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
                "No active effects"
            } else {
                "Not attached"
            }));
        }
        for (i, effect) in effects.iter().enumerate().filter(|_| attached) {
            // Keeps its row when the effects above it end.
            let same = effects[..i].iter().filter(|other| other.id == effect.id);
            let row_id = format!("effect-{}-{}", effect.id, same.count());
            view = view.child(
                row()
                    .min_h(dp(36.))
                    .gap_2()
                    .child(self.effect_name(context.game, i64::from(effect.id), row_id, cx))
                    .child(muted(format_effect_time(effect.time_left)))
                    .child(
                        self.icon_button(
                            format!("remove-effect-{i}-{}", effect.id),
                            "close",
                            format!("Remove effect {}", effect.id),
                            Action::RemoveEffect(context, effect.id),
                            !self.is_working(),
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

fn format_effect_time(time_left: Option<f32>) -> String {
    match time_left {
        Some(time) => format!("{time:.1} s"),
        None => "Lasting".into(),
    }
}

fn parse_act_number(raw: Option<&str>) -> Option<u32> {
    raw.and_then(|act| act.trim().parse::<u32>().ok())
}

/// Effects only have names where the app has the Bosses & AI page.
#[cfg(not(feature = "inspector"))]
impl Desktop {
    fn ensure_labels(&self, _: &Context<Self>) {}

    fn effect_name(&self, _: Game, id: i64, _: String, _: &Context<Self>) -> Div {
        label(id.to_string()).flex_1()
    }
}

/// The animation an enemy plays.
fn playing(target: &veyveytool_core::target::Target) -> Div {
    let animation = target.animation.clone().unwrap_or("—".into());
    row()
        .gap_2()
        .child(muted("Animation").w(dp(84.)))
        .child(label(animation).truncate())
}

#[cfg(test)]
mod tests {
    use super::{format_effect_time, parse_act_number};

    #[test]
    fn format_effect_time_formats_seconds_or_lasting() {
        assert_eq!(format_effect_time(Some(12.34)), "12.3 s");
        assert_eq!(format_effect_time(None), "Lasting");
    }

    #[test]
    fn parse_act_number_trims_and_rejects_non_numeric() {
        assert_eq!(parse_act_number(Some(" 42 ")), Some(42));
        assert_eq!(parse_act_number(Some("idle")), None);
        assert_eq!(parse_act_number(None), None);
    }
}
