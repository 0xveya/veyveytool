//! The AI pane's "At this position" mode: what the boss does where you stand, read from
//! its battle script by `veyveytool-fight`. Act odds with what each act does
//! (approach, attacks, combo odds), which act follows (AI memory an act
//! sets), what it does after an act, and the act table by distance.
use super::*;
use gpui::component::menu::ContextMenuExt as _;
use veyveytool_inspector::Situation;
use veyveytool_inspector::fight::{Band, Odds, Outcome, Step, human};

/// An act, its plan and (when it sets AI memory) the next pick.
type ActPlan = (u32, Vec<Outcome>, Option<(BTreeMap<i64, f64>, Odds)>);

pub(in crate::app) struct FightResults {
    odds: Odds,
    bands: Vec<Band>,
    plans: Vec<ActPlan>,
    after: Vec<Outcome>,
    memory: Vec<i64>,
}

fn percent(p: f64) -> String {
    let v = p * 100.0;
    if v > 0.0 && v < 1.0 {
        "<1%".into()
    } else {
        format!("{:.0}%", v.round())
    }
}

/// One plan as a short chain: "closes to 3 m (runs past 5 m) → a3003 → a3005".
fn act_line(steps: &[Step], attack_name: impl Fn(u32) -> String) -> String {
    let shown: Vec<&Step> = steps.iter().filter(|s| !s.is_bookkeeping()).collect();
    if shown.is_empty() {
        return "stays put".into();
    }
    let num = veyveytool_inspector::fight::expr::num;
    shown
        .into_iter()
        .map(|step| match step {
            Step::Approach {
                stop,
                run_from,
                guard,
            } => {
                let mut s = match stop {
                    Some(d) => format!("closes to {} m", num(*d)),
                    None => "closes in".to_owned(),
                };
                if let Some(r) = run_from.filter(|r| *r < 100.0 && stop.is_none_or(|s| *r > s)) {
                    s.push_str(&format!(" (runs past {} m)", num(r)));
                }
                if let Some(g) = guard.filter(|g| *g > 0.0) {
                    s.push_str(&format!(", guards {}%", num(g)));
                }
                s
            }
            Step::Attack { anim, .. } => match attack_name(*anim).as_str() {
                "Attack" | "Combo attack" | "Animation" => format!("a{anim}"),
                name => format!("{name} a{anim}"),
            },
            other => other.describe(),
        })
        .collect::<Vec<_>>()
        .join(" → ")
}

impl Desktop {
    pub(super) fn fight_for(
        &mut self,
        title: Title,
        data: &EnemyData,
        script: usize,
    ) -> Arc<veyveytool_inspector::Fight> {
        let key = self.inspector.source_key(title, data, script);
        self.inspector
            .fights
            .entry(key)
            .or_insert_with(|| {
                Arc::new(veyveytool_inspector::Fight::new(
                    &data.scripts[script].functions,
                ))
            })
            .clone()
    }

    pub(super) fn situation(&self) -> Situation {
        Situation {
            distance: self.inspector.stand,
            angle: self.inspector.angle,
            hp: self.inspector.boss_hp,
            numbers: self.inspector.memory.clone(),
            flags: self.inspector.flags.clone(),
            ..Situation::default()
        }
    }

    fn fight_results(
        &mut self,
        title: Title,
        data: &EnemyData,
        script: usize,
    ) -> Arc<FightResults> {
        let fight = self.fight_for(title, data, script);
        let sit = self.situation();
        let key = format!("{}/{sit:?}", self.inspector.source_key(title, data, script));
        if let Some((k, r)) = &self.inspector.fight_cache
            && *k == key
        {
            return r.clone();
        }
        let odds = fight.odds(&sit);
        let bands = fight.bands(&sit, 20.0, 0.5);
        let plans = odds
            .acts
            .iter()
            .take(16)
            .map(|a| {
                let plan = fight.plan(a.act, &sit);
                let sets_memory = plan
                    .iter()
                    .chain(fight.after_plan(&sit).iter())
                    .any(|o| o.steps.iter().any(|s| matches!(s, Step::SetFlag { .. })));
                let follow = sets_memory.then(|| fight.follow_up(a.act, &sit));
                (a.act, plan, follow)
            })
            .collect();
        let results = Arc::new(FightResults {
            after: fight.after_plan(&sit),
            memory: fight.memory_reads(),
            odds,
            bands,
            plans,
        });
        self.inspector.fight_cache = Some((key, results.clone()));
        results
    }

    pub(super) fn fight_view(
        &mut self,
        context: FeatureContext,
        title: Title,
        data: &EnemyData,
        script_index: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "viewer3d")]
        self.ensure_thumbnails(cx);
        let mut fight = self.fight_for(title, data, script_index);
        let mut script_index = script_index;
        let mut redirected = None;
        if !fight.has_activate() {
            // Battle entry scripts often only hand off to a sub-goal script
            // (DS3's 511000_battle -> Gunda_battle): show the first with acts.
            for i in 0..data.scripts.len() {
                let candidate = self.fight_for(title, data, i);
                if candidate.has_activate() {
                    redirected = Some(data.scripts[script_index].file.clone());
                    fight = candidate;
                    script_index = i;
                    break;
                }
            }
        }
        let script = &data.scripts[script_index];
        let scope = labels::scope(title, data, script_index, script.activate());
        if !fight.has_activate() {
            return column()
                .p_4()
                .child(card_title("No act table in this script"))
                .into_any_element();
        }
        let results = self.fight_results(title, data, script_index);
        let game = context.game;
        let key = self.act_key(game, data, script.battle_id);
        let accent = self.ui.appearance.accent();
        let stand = self.inspector.stand;
        let angle = self.inspector.angle;
        let hp = self.inspector.boss_hp;
        // Where you stand.
        let mut controls = column()
            .flex_shrink_0()
            .gap_1()
            .p_2()
            .border_b_1()
            .border_color(rgb(DIVIDER))
            .child(
                row()
                    .gap_1()
                    .flex_wrap()
                    .child(label("Player position").text_size(px(12.)))
                    .child(
                        self.chip(
                            "fight-closer",
                            "−",
                            InspectorAction::Stand(stand - 0.5),
                            false,
                            cx,
                        )
                        .xsmall(),
                    )
                    .child(
                        label(format!("{stand:.1} m"))
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(
                        self.chip(
                            "fight-farther",
                            "+",
                            InspectorAction::Stand(stand + 0.5),
                            false,
                            cx,
                        )
                        .xsmall(),
                    )
                    .children(
                        [
                            (0.0, "in front"),
                            (90.0, "right"),
                            (180.0, "behind"),
                            (270.0, "left"),
                        ]
                        .map(|(a, name)| {
                            self.chip(
                                format!("fight-angle-{name}"),
                                name,
                                InspectorAction::StandAngle(a),
                                (angle - a).abs() < 1.0,
                                cx,
                            )
                            .xsmall()
                        }),
                    )
                    .when(
                        ![0.0, 90.0, 180.0, 270.0]
                            .iter()
                            .any(|a| (angle - a).abs() < 1.0),
                        |r| r.child(muted(format!("{angle:.0}°")).text_size(px(11.))),
                    )
                    .child(div().w(px(10.)))
                    .child(label("Its HP").text_size(px(12.)))
                    .children([1.0, 0.75, 0.5, 0.25].map(|v| {
                        self.chip(
                            format!("fight-hp-{}", (v * 100.0) as u32),
                            format!("{}%", (v * 100.0) as u32),
                            InspectorAction::BossHp(v),
                            (hp - v).abs() < 0.01,
                            cx,
                        )
                        .xsmall()
                    })),
            );
        if !results.memory.is_empty() {
            let mut memory = row()
                .gap_1()
                .flex_wrap()
                .child(muted("AI memory (openers, phases, combos)").text_size(px(11.)));
            for index in &results.memory {
                let value = self.inspector.memory.get(index).copied().unwrap_or(0.0);
                let next = if value >= 2.0 { 0.0 } else { value + 1.0 };
                memory = memory.child(
                    self.chip(
                        format!("fight-mem-{index}"),
                        self.named_text(&scope, &format!("#{index} = {value}")),
                        InspectorAction::Memory(*index, next),
                        value != 0.0,
                        cx,
                    )
                    .xsmall()
                    .tooltip(format!("AI memory #{index}"))
                    .context_menu(self.symbol_menu(
                        scope.clone(),
                        format!("#{index}"),
                        cx,
                    )),
                );
            }
            controls = controls.child(memory);
        }
        if !results.odds.assumptions.is_empty() {
            let mut flags = row()
                .gap_1()
                .flex_wrap()
                .child(muted("Assume").text_size(px(11.)));
            for raw in &results.odds.assumptions {
                let on = self
                    .inspector
                    .flags
                    .get(raw)
                    .copied()
                    .unwrap_or(raw.starts_with("IsFinishTimer"));
                let text = human::query(&veyveytool_inspector::fight::expr::expr(&format!(
                    "ai:{raw}"
                )))
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| raw.clone());
                flags = flags.child(
                    self.chip(
                        format!("fight-flag-{raw}"),
                        self.named_text(&scope, &text),
                        InspectorAction::Flag(raw.clone(), !on),
                        on,
                        cx,
                    )
                    .xsmall()
                    .tooltip(raw.clone())
                    .context_menu(self.symbol_menu(
                        scope.clone(),
                        format!("ai:{raw}"),
                        cx,
                    )),
                );
            }
            controls = controls.child(flags);
        }
        // Acts: "Act 02 30% → closes to 3 m → a3005".
        let mut acts = column().gap_1p5().p_2();
        if let Some(from) = &redirected {
            acts = acts.child(muted(format!("{from} → {}", script.file)).text_size(px(11.)));
        }
        if results.odds.acts.is_empty() {
            acts = acts.child(muted("No act here").text_size(px(12.)));
        }
        let practice_ok = self.snapshot.game == Some(Game::DarkSouls1)
            && game == Game::DarkSouls1
            && self.snapshot.target.as_ref().and_then(|t| t.battle_id) == Some(script.battle_id);
        for (act, plan, follow) in &results.plans {
            let odds = results.odds.acts.iter().find(|a| a.act == *act);
            let chance = odds.map(|a| a.chance).unwrap_or(0.0);
            let name = self.act_name(game, &key, *act).map(str::to_owned);
            let head = row()
                .gap_1()
                .flex_shrink_0()
                .child(
                    self.button(
                        format!("fight-name-{act}"),
                        match &name {
                            Some(n) => format!("Act {act:02} · {n}"),
                            None => format!("Act {act:02}"),
                        },
                        Action::EditAct(key.clone(), *act),
                        true,
                        cx,
                    )
                    .xsmall()
                    .ghost()
                    .tooltip("Rename"),
                )
                .child(
                    label(percent(chance))
                        .text_size(px(12.))
                        .text_color(rgb(accent))
                        .w(px(34.)),
                );
            let lines: Vec<Div> = plan
                .iter()
                .enumerate()
                .map(|(i, outcome)| {
                    let anims: Vec<u64> = outcome
                        .steps
                        .iter()
                        .filter_map(Step::animation)
                        .map(u64::from)
                        .collect();
                    let text = self.named_text(
                        &scope,
                        &act_line(&outcome.steps, |animation| {
                            self.attack_label(game, data, u64::from(animation))
                        }),
                    );
                    row()
                        .gap_1()
                        .flex_1()
                        .min_w_0()
                        .when(plan.len() > 1, |r| {
                            r.child(muted(percent(outcome.chance)).text_size(px(11.)).w(px(30.)))
                        })
                        .child(label(format!("→ {text}")).text_size(px(12.)).flex_1())
                        .when(!anims.is_empty(), |r| {
                            let r = r.child(
                                self.chip(
                                    format!("fight-play-{act}-{i}"),
                                    "▶",
                                    InspectorAction::PlaySequence(anims.clone()),
                                    false,
                                    cx,
                                )
                                .xsmall()
                                .tooltip("Play in the timeline and 3D view"),
                            );
                            #[cfg(feature = "viewer3d")]
                            let r = r.child(self.copy_gif_icon(
                                format!("fight-gif-{act}-{i}"),
                                anims.clone(),
                                cx,
                            ));
                            r
                        })
                })
                .collect();
            let practice = (game == Game::DarkSouls1).then(|| {
                self.button(
                    format!("fight-practice-{act}"),
                    "Repeat in game",
                    Action::Ds1Practice(veyveytool_core::ds1_practice::Action::RepeatAct(Some(
                        *act,
                    ))),
                    self.ready() && self.snapshot.game == Some(Game::DarkSouls1),
                    cx,
                )
                .xsmall()
                .ghost()
                .tooltip(if practice_ok {
                    "The boss you target in the game does this act over and over"
                } else {
                    "Targets the nearest enemy, then makes it do this act over and over"
                })
            });
            let mut entry = column().gap_0p5();
            let mut lines = lines.into_iter();
            let mut first = row().gap_1().child(head);
            if plan.len() == 1 {
                first = first.children(lines.next());
            } else if plan.is_empty() {
                first = first.child(
                    muted("→ act function not found")
                        .text_size(px(12.))
                        .flex_1(),
                );
            } else {
                first = first.child(div().flex_1());
            }
            entry = entry.child(first.children(practice));
            for line in lines {
                entry = entry.child(row().pl(px(24.)).child(line));
            }
            let mut extra = Vec::new();
            if let Some(notes) = odds.map(|a| &a.notes).filter(|n| !n.is_empty()) {
                extra.push(muted(format!("cooldown {}", notes.join("; "))).text_size(px(11.)));
            }
            if let Some((set, next)) = follow {
                let sets = set
                    .iter()
                    .map(|(k, v)| self.named_text(&scope, &format!("#{k} = {v}")))
                    .collect::<Vec<_>>()
                    .join(", ");
                let next_text = next
                    .acts
                    .iter()
                    .take(4)
                    .map(|a| format!("Act {:02} {}", a.act, percent(a.chance)))
                    .collect::<Vec<_>>()
                    .join(" · ");
                extra.push(
                    muted(format!(
                        "then ({sets}) {}",
                        if next_text.is_empty() {
                            "no act".into()
                        } else {
                            next_text
                        }
                    ))
                    .text_size(px(11.))
                    .text_color(rgb(YES)),
                );
            }
            for e in extra {
                entry = entry.child(row().pl(px(24.)).child(e));
            }
            #[cfg(feature = "viewer3d")]
            let thumb = Some(
                self.act_thumbnail(
                    title,
                    data,
                    plan.first()
                        .and_then(|o| {
                            o.steps.iter().find_map(|s| match s {
                                Step::Attack { anim, .. } => Some(*anim),
                                _ => None,
                            })
                        })
                        .map(u64::from),
                    false,
                )
                .w(px(64.))
                .h(px(48.))
                .flex_shrink_0(),
            );
            #[cfg(not(feature = "viewer3d"))]
            let thumb = None::<Div>;
            acts = acts.child(
                row()
                    .gap_2()
                    .items_start()
                    .children(thumb)
                    .child(entry.flex_1().min_w_0()),
            );
        }
        if results.odds.none > 0.01 {
            acts = acts.child(
                row()
                    .gap_1()
                    .child(muted("No act").text_size(px(12.)).px_2())
                    .child(muted(percent(results.odds.none)).text_size(px(12.))),
            );
        }
        if !results.after.is_empty() {
            let text = results
                .after
                .iter()
                .take(6)
                .map(|o| {
                    format!(
                        "{} {}",
                        percent(o.chance),
                        act_line(&o.steps, |animation| self.attack_label(
                            game,
                            data,
                            u64::from(animation)
                        ))
                    )
                })
                .collect::<Vec<_>>()
                .join(" · ");
            acts = acts.child(
                column()
                    .gap_0p5()
                    .pt_2()
                    .child(card_title("After each act").text_size(px(13.)))
                    .child(muted(text).text_size(px(11.5))),
            );
        }
        // By distance.
        let mut bands = column()
            .gap_0p5()
            .child(card_title("By distance").text_size(px(13.)));
        for b in &results.bands {
            let here = stand >= b.from && stand <= b.to + 0.49;
            let text = if b.acts.is_empty() {
                "—".to_owned()
            } else {
                b.acts
                    .iter()
                    .take(6)
                    .map(|(a, c)| format!("Act {a:02} {}", percent(*c)))
                    .collect::<Vec<_>>()
                    .join(" · ")
            };
            let range = if b.to >= 19.9 {
                format!("{:.1} m +", b.from)
            } else {
                format!("{:.1}–{:.1} m", b.from, b.to + 0.5)
            };
            bands = bands.child(
                row()
                    .gap_2()
                    .px_1()
                    .rounded_sm()
                    .when(here, |r| r.bg(rgb(HOVER)))
                    .child(muted(range).text_size(px(11.)).w(px(76.)))
                    .child(label(text).text_size(px(11.))),
            );
        }
        if results.odds.incomplete {
            bands = bands.child(
                muted("Some branches were cut off (loops or too many paths).").text_size(px(10.5)),
            );
        }
        let scroll = self
            .ui
            .scrolls
            .entry(format!("inspector-fight-{title:?}"))
            .or_default()
            .clone();
        column()
            .size_full()
            .child(controls)
            .child(
                div()
                    .id(SharedString::from(format!(
                        "inspector-fight-body-{title:?}"
                    )))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .vertical_scrollbar(&scroll)
                    .child(acts)
                    .child(div().p_2().child(bands)),
            )
            .into_any_element()
    }
}
