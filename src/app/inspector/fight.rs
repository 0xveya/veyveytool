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

struct FightResults {
    odds: Odds,
    bands: Vec<Band>,
    plans: Vec<ActPlan>,
    after: Vec<Outcome>,
    memory: Vec<i64>,
}

/// The act list of one evaluated script and how its acts are named.
struct ActList<'a> {
    game: Game,
    script: ScriptRef<'a>,
    results: &'a FightResults,
    scope: veyveytool_labels::Scope,
    /// The enemy's key in the act names.
    key: String,
    /// The boss targeted in the game runs this script.
    practice_ok: bool,
}

/// Parsed fights by script, and the last situation evaluated.
#[derive(Default)]
pub(super) struct State {
    scripts: HashMap<String, Arc<veyveytool_inspector::Fight>>,
    results: Option<(String, Arc<FightResults>)>,
}

pub(super) fn percent(p: f64) -> String {
    let v = p * 100.0;
    if v > 0.0 && v < 1.0 {
        "<1%".into()
    } else {
        format!("{:.0}%", v.round())
    }
}

fn next_memory_value(current: f64) -> f64 {
    if current >= 2.0 { 0.0 } else { current + 1.0 }
}

fn format_band_range(from: f32, to: f32) -> String {
    if to >= 19.9 {
        format!("{from:.1} m +")
    } else {
        format!("{from:.1}–{:.1} m", to + 0.5)
    }
}

fn band_contains(from: f32, to: f32, stand: f32) -> bool {
    stand >= from && stand <= to + 0.49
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
    pub(super) fn fight_for(&mut self, script: ScriptRef<'_>) -> Arc<veyveytool_inspector::Fight> {
        let key = self.inspector.source_key(script);
        self.inspector
            .fights
            .scripts
            .entry(key)
            .or_insert_with(|| Arc::new(veyveytool_inspector::Fight::new(&script.get().functions)))
            .clone()
    }

    /// The script that picks acts. Battle entry scripts often only hand off to
    /// a sub-goal script (DS3's 511000_battle -> Gunda_battle): then the first
    /// one with acts.
    pub(super) fn script_with_acts<'a>(&mut self, script: ScriptRef<'a>) -> Option<ScriptRef<'a>> {
        std::iter::once(script.index)
            .chain(0..script.data.scripts.len())
            .map(|index| script.at(index))
            .find(|script| self.fight_for(*script).has_activate())
    }

    pub(super) fn situation(&self, title: Title) -> Situation {
        Situation {
            distance: self.inspector.encounters[title].player.distance,
            angle: self.inspector.encounters[title].player.angle,
            hp: self.inspector.encounters[title].player.boss_hp,
            numbers: self.inspector.encounters[title].player.memory.clone(),
            flags: self.inspector.encounters[title].player.flags.clone(),
            ..Situation::default()
        }
    }

    fn fight_results(&mut self, script: ScriptRef<'_>) -> Arc<FightResults> {
        let fight = self.fight_for(script);
        let sit = self.situation(script.title);
        let key = format!("{}/{sit:?}", self.inspector.source_key(script));
        if let Some((k, r)) = &self.inspector.fights.results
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
        self.inspector.fights.results = Some((key, results.clone()));
        results
    }

    /// Conditions the AI checks that the tool can't read, as on/off choices.
    pub(super) fn assumption_row(
        &self,
        title: Title,
        id: &str,
        assumptions: &[String],
        scope: &veyveytool_labels::Scope,
        cx: &Context<Self>,
    ) -> Div {
        let mut row = row()
            .gap_1()
            .flex_wrap()
            .child(muted("Assume").text_size(dp(11.)));
        for raw in assumptions {
            let on = self.inspector.encounters[title]
                .player
                .flags
                .get(raw)
                .copied()
                .unwrap_or(raw.starts_with("IsFinishTimer"));
            let text = human::query(&veyveytool_inspector::fight::expr::expr(&format!(
                "ai:{raw}"
            )))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| raw.clone());
            row = row.child(
                self.chip(
                    format!("{id}-{raw}"),
                    self.named_text(scope, &text),
                    EncounterAction::Flag(raw.clone(), !on).of(title),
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
        row
    }

    fn fight_controls(
        &self,
        title: Title,
        results: &FightResults,
        scope: &veyveytool_labels::Scope,
        cx: &Context<Self>,
    ) -> Div {
        let stand = self.inspector.encounters[title].player.distance;
        let angle = self.inspector.encounters[title].player.angle;
        let hp = self.inspector.encounters[title].player.boss_hp;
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
                    .child(label("Player position").text_size(dp(12.)))
                    .child(
                        self.chip(
                            "fight-closer",
                            "−",
                            EncounterAction::Stand(stand - 0.5).of(title),
                            false,
                            cx,
                        )
                        .xsmall(),
                    )
                    .child(
                        label(format!("{stand:.1} m"))
                            .text_size(dp(12.))
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(
                        self.chip(
                            "fight-farther",
                            "+",
                            EncounterAction::Stand(stand + 0.5).of(title),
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
                                EncounterAction::StandAngle(a).of(title),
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
                        |r| r.child(muted(format!("{angle:.0}°")).text_size(dp(11.))),
                    )
                    .child(div().w(dp(10.)))
                    .child(label("Its HP").text_size(dp(12.)))
                    .children([1.0, 0.75, 0.5, 0.25].map(|v| {
                        self.chip(
                            format!("fight-hp-{}", (v * 100.0) as u32),
                            format!("{}%", (v * 100.0) as u32),
                            EncounterAction::BossHp(v).of(title),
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
                .child(muted("AI memory").text_size(dp(11.)));
            for index in &results.memory {
                let value = self.inspector.encounters[title]
                    .player
                    .memory
                    .get(index)
                    .copied()
                    .unwrap_or(0.0);
                let next = next_memory_value(value);
                memory = memory.child(
                    self.chip(
                        format!("fight-mem-{index}"),
                        self.named_text(scope, &format!("#{index} = {value}")),
                        EncounterAction::Memory(*index, next).of(title),
                        value != 0.0,
                        cx,
                    )
                    .xsmall()
                    .tooltip(format!(
                        "AI memory #{index}: openers, phases and combos it keeps"
                    ))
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
            controls = controls.child(self.assumption_row(
                title,
                "fight-flag",
                &results.odds.assumptions,
                scope,
                cx,
            ));
        }
        controls
    }

    fn fight_outcome_line(
        &self,
        list: &ActList<'_>,
        act: u32,
        index: usize,
        outcome: &Outcome,
        show_chance: bool,
        cx: &Context<Self>,
    ) -> Div {
        let anims: Vec<u64> = outcome
            .steps
            .iter()
            .filter_map(Step::animation)
            .map(u64::from)
            .collect();
        let text = self.named_text(
            &list.scope,
            &act_line(&outcome.steps, |animation| {
                self.attack_label(list.script.title, list.script.data, u64::from(animation))
            }),
        );
        row()
            .gap_1()
            .flex_1()
            .min_w_0()
            .when(show_chance, |r| {
                r.child(muted(percent(outcome.chance)).text_size(dp(11.)).w(dp(30.)))
            })
            .child(label(format!("→ {text}")).text_size(dp(12.)).flex_1())
            .when(!anims.is_empty(), |r| {
                let r = r.child(
                    self.chip(
                        format!("fight-play-{act}-{index}"),
                        "▶",
                        EncounterAction::PlaySequence(anims.clone()).of(list.script.title),
                        false,
                        cx,
                    )
                    .xsmall()
                    .tooltip("Play in the timeline and 3D view"),
                );
                #[cfg(feature = "viewer3d")]
                let r = r.child(self.copy_gif_icon(
                    list.script.title,
                    format!("fight-gif-{act}-{index}"),
                    anims.clone(),
                    cx,
                ));
                r
            })
    }

    fn fight_act_row(
        &self,
        list: &ActList<'_>,
        (act, plan, follow): &ActPlan,
        cx: &Context<Self>,
    ) -> Div {
        let odds = list.results.odds.acts.iter().find(|a| a.act == *act);
        let chance = odds.map(|a| a.chance).unwrap_or(0.0);
        let name = self.act_name(list.game, &list.key, *act).map(str::to_owned);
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
                    Action::EditAct(list.game, list.key.clone(), *act),
                    true,
                    cx,
                )
                .xsmall()
                .ghost()
                .tooltip("Rename"),
            )
            .child(
                label(percent(chance))
                    .text_size(dp(12.))
                    .text_color(rgb(self.ui.appearance.accent()))
                    .w(dp(34.)),
            );
        let show_chance = plan.len() > 1;
        let mut lines = plan
            .iter()
            .enumerate()
            .map(|(i, outcome)| self.fight_outcome_line(list, *act, i, outcome, show_chance, cx));
        let practice = (list.game == Game::DarkSouls1).then(|| {
            self.button(
                format!("fight-practice-{act}"),
                "Repeat in game",
                Action::Ds1Practice(veyveytool_core::ds1_practice::Action::RepeatAct(Some(*act))),
                self.ready() && self.snapshot.game == Some(Game::DarkSouls1),
                cx,
            )
            .xsmall()
            .ghost()
            .tooltip(if list.practice_ok {
                "The boss you target in the game does this act over and over"
            } else {
                "Targets the nearest enemy, then makes it do this act over and over"
            })
        });
        let mut entry = column().gap_0p5();
        let mut first = row().gap_1().child(head);
        if plan.len() == 1 {
            first = first.children(lines.next());
        } else if plan.is_empty() {
            first = first.child(
                muted("→ act function not found")
                    .text_size(dp(12.))
                    .flex_1(),
            );
        } else {
            first = first.child(div().flex_1());
        }
        entry = entry.child(first.children(practice));
        for line in lines {
            entry = entry.child(row().pl(dp(24.)).child(line));
        }
        if let Some(notes) = odds.map(|a| &a.notes).filter(|n| !n.is_empty()) {
            entry = entry.child(
                row()
                    .pl(dp(24.))
                    .child(muted(format!("cooldown {}", notes.join("; "))).text_size(dp(11.))),
            );
        }
        if let Some((set, next)) = follow {
            let sets = set
                .iter()
                .map(|(k, v)| self.named_text(&list.scope, &format!("#{k} = {v}")))
                .collect::<Vec<_>>()
                .join(", ");
            let next_text = next
                .acts
                .iter()
                .take(4)
                .map(|a| format!("Act {:02} {}", a.act, percent(a.chance)))
                .collect::<Vec<_>>()
                .join(" · ");
            entry = entry.child(
                row().pl(dp(24.)).child(
                    muted(format!(
                        "then ({sets}) {}",
                        if next_text.is_empty() {
                            "no act".into()
                        } else {
                            next_text
                        }
                    ))
                    .text_size(dp(11.))
                    .text_color(rgb(YES)),
                ),
            );
        }
        #[cfg(feature = "viewer3d")]
        let thumb = Some(
            self.act_thumbnail(
                list.script.title,
                list.script.data,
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
            .w(dp(64.))
            .h(dp(48.))
            .flex_shrink_0(),
        );
        #[cfg(not(feature = "viewer3d"))]
        let thumb = None::<Div>;
        row()
            .gap_2()
            .items_start()
            .children(thumb)
            .child(entry.flex_1().min_w_0())
    }

    fn fight_acts_section(
        &self,
        list: &ActList<'_>,
        redirected: Option<&str>,
        cx: &Context<Self>,
    ) -> Div {
        let results = list.results;
        let mut acts = column().gap_1p5().p_2();
        if let Some(from) = redirected {
            acts = acts
                .child(muted(format!("{from} → {}", list.script.get().file)).text_size(dp(11.)));
        }
        if results.odds.acts.is_empty() {
            acts = acts.child(muted("No act here").text_size(dp(12.)));
        }
        for plan in &results.plans {
            acts = acts.child(self.fight_act_row(list, plan, cx));
        }
        if results.odds.none > 0.01 {
            acts = acts.child(
                row()
                    .gap_1()
                    .child(muted("No act").text_size(dp(12.)).px_2())
                    .child(muted(percent(results.odds.none)).text_size(dp(12.))),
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
                        act_line(&o.steps, |animation| {
                            self.attack_label(
                                list.script.title,
                                list.script.data,
                                u64::from(animation),
                            )
                        })
                    )
                })
                .collect::<Vec<_>>()
                .join(" · ");
            acts = acts.child(
                column()
                    .gap_0p5()
                    .pt_2()
                    .child(card_title("After each act").text_size(dp(13.)))
                    .child(muted(text).text_size(dp(11.5))),
            );
        }
        acts
    }

    fn fight_bands_section(&self, title: Title, results: &FightResults) -> Div {
        let stand = self.inspector.encounters[title].player.distance;
        let mut bands = column()
            .gap_0p5()
            .child(card_title("By distance").text_size(dp(13.)));
        for b in &results.bands {
            let here = band_contains(b.from, b.to, stand);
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
            bands = bands.child(
                row()
                    .gap_2()
                    .px_1()
                    .rounded_sm()
                    .when(here, |r| r.bg(rgb(HOVER)))
                    .child(
                        muted(format_band_range(b.from, b.to))
                            .text_size(dp(11.))
                            .w(dp(76.)),
                    )
                    .child(label(text).text_size(dp(11.))),
            );
        }
        if results.odds.incomplete {
            bands = bands.child(
                muted("Some branches were cut off (loops or too many paths).").text_size(dp(10.5)),
            );
        }
        bands
    }

    pub(super) fn fight_view(
        &mut self,
        context: FeatureContext,
        chosen: ScriptRef<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "viewer3d")]
        self.ensure_thumbnails(cx);
        let Some(script) = self.script_with_acts(chosen) else {
            return column()
                .p_4()
                .child(card_title("No act table in this script"))
                .into_any_element();
        };
        let title = script.title;
        let redirected = (script.index != chosen.index).then_some(chosen.get().file.as_str());
        let scope = script.act_scope();
        let results = self.fight_results(script);
        let controls = self.fight_controls(title, &results, &scope, cx);
        let battle_id = script.get().battle_id;
        let list = ActList {
            game: context.game,
            script,
            results: &results,
            scope,
            key: self.act_key(context.game, script.data, battle_id),
            practice_ok: self.snapshot.game == Some(Game::DarkSouls1)
                && context.game == Game::DarkSouls1
                && self.snapshot.target.as_ref().and_then(|t| t.battle_id) == Some(battle_id),
        };
        let acts = self.fight_acts_section(&list, redirected, cx);
        let bands = self.fight_bands_section(title, &results);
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

#[cfg(test)]
mod tests {
    use super::{Step, act_line, band_contains, format_band_range, next_memory_value, percent};

    #[test]
    fn act_line_formats_approach_and_attack_chains() {
        let steps = vec![
            Step::Approach {
                stop: Some(3.0),
                run_from: Some(5.0),
                guard: Some(50.0),
            },
            Step::Attack {
                anim: 3003,
                goal: "Attack".into(),
            },
            Step::Attack {
                anim: 3005,
                goal: "Combo".into(),
            },
        ];
        assert_eq!(
            act_line(&steps, |a| if a == 3005 {
                "Spin".into()
            } else {
                "Attack".into()
            }),
            "closes to 3 m (runs past 5 m), guards 50% → a3003 → Spin a3005"
        );
        assert_eq!(act_line(&[], |_| "Attack".into()), "stays put");
    }

    #[test]
    fn band_helpers_and_memory_cycling_behave_as_expected() {
        assert_eq!(format_band_range(0.0, 2.5), "0.0–3.0 m");
        assert_eq!(format_band_range(12.0, 20.0), "12.0 m +");
        assert!(band_contains(2.0, 4.0, 4.4));
        assert!(!band_contains(2.0, 4.0, 4.5));
        assert_eq!(next_memory_value(0.0), 1.0);
        assert_eq!(next_memory_value(2.0), 0.0);
        assert_eq!(percent(0.005), "<1%");
    }

    #[test]
    fn percent_formats_tiny_and_rounded_probabilities() {
        assert_eq!(percent(0.0), "0%");
        assert_eq!(percent(0.004), "<1%");
        assert_eq!(percent(0.336), "34%");
        assert_eq!(percent(1.0), "100%");
    }
}
