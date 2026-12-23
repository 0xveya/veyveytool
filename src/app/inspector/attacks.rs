use super::*;

impl Desktop {
    /// "3000/3001" for an act of a battle script, loading it in the
    /// background the first time (used by the Target view's act list).
    pub(in crate::app) fn inspector_attacks(
        &mut self,
        battle_id: u32,
        act: u32,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let title = Title::DarkSoulsRemastered;
        self.ensure_catalog(title, cx);
        let chr = self.encounter_for_battle(title, battle_id)?;
        self.ensure_enemy(title, chr, cx);
        let Some(Load::Ready(data)) = self.inspector.enemies.data.get(&(title, chr)) else {
            return None;
        };
        let script = data.scripts.iter().find(|s| s.battle_id == battle_id)?;
        let act = script.acts.iter().find(|a| a.number == act)?;
        let mut ids: Vec<String> = Vec::new();
        for attack in act.attacks.iter().filter(|a| a.animation >= 1000) {
            let id = attack.animation.to_string();
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        Some(ids.join("/"))
    }

    /// Advance the shared playhead (timeline and 3D view), looping.
    pub(super) fn tick_playback(&mut self, length: f32, window: &mut Window) {
        if let Some((started, from)) = self.inspector.playback.playing {
            let t = from + started.elapsed().as_secs_f32();
            if t > length
                && let Some(next) = self.inspector.playback.sequence.pop_front()
            {
                if let Some(done) = self.inspector.playback.animation {
                    self.inspector.playback.chain.push(done);
                }
                self.inspector.playback.start(next);
                window.request_animation_frame();
                return;
            }
            self.inspector.playback.playhead = if t > length + 0.4 {
                self.inspector.playback.playing = Some((std::time::Instant::now(), 0.));
                0.
            } else {
                t.min(length)
            };
            window.request_animation_frame();
        }
    }

    /// Act-name key of the selected enemy, as the Target view uses it.
    pub(super) fn act_key(&self, game: Game, data: &Arc<EnemyData>, battle_id: u32) -> String {
        if game == Game::DarkSouls1 {
            battle_id.to_string()
        } else {
            data.enemy.key()
        }
    }

    pub(in crate::app) fn inspector_act_keys(&self, game: Game, enemy: &str) -> Vec<String> {
        if game == Game::DarkSouls1 {
            return vec![enemy.into()];
        }
        let Some(title) = title_of(game) else {
            return vec![enemy.into()];
        };
        let aliases = |encounter: &veyveytool_inspector::Enemy| {
            let mut keys = vec![encounter.key()];
            if let Some(legacy) = veyveytool_core::acts::model_key(game, None, encounter.chr) {
                keys.push(legacy);
            }
            keys.extend(encounter.names.iter().cloned());
            keys.push(encounter.model());
            keys
        };
        if let Some(target) = self
            .snapshot
            .target
            .as_ref()
            .filter(|target| target.name.trim() == enemy)
            && let (Some(model), Some(think)) = (target.model, target.think_param)
            && let Some(Load::Ready(catalog)) = self.inspector.enemies.catalogs.get(&title)
            && let Some(encounter) = catalog
                .enemies
                .iter()
                .find(|row| row.chr == model && row.think_param == Some(think))
        {
            return aliases(encounter);
        }
        if let Some(data) = self.current(title) {
            let keys = aliases(&data.enemy);
            if keys.iter().any(|key| key == enemy) {
                return keys;
            }
        }
        if let Some(Load::Ready(catalog)) = self.inspector.enemies.catalogs.get(&title) {
            let mut matches = catalog
                .enemies
                .iter()
                .map(aliases)
                .filter(|keys| keys.iter().any(|key| key == enemy));
            if let Some(keys) = matches.next()
                && matches.next().is_none()
            {
                return keys;
            }
        }
        vec![enemy.into()]
    }

    pub(super) fn attack_label(&self, game: Game, data: &Arc<EnemyData>, animation: u64) -> String {
        for (index, script) in data.scripts.iter().enumerate() {
            let scope = labels::scope(
                title_of(game).unwrap_or(Title::DarkSoulsRemastered),
                data,
                index,
                None,
            );
            if let Some(name) = self
                .inspector
                .labels
                .book
                .name(&scope.key(veyveytool_labels::Kind::Attack, &animation.to_string()))
            {
                return name.into();
            }
            let key = self.act_key(game, data, script.battle_id);
            for act in &script.acts {
                if act
                    .attacks
                    .iter()
                    .any(|a| u64::from(a.animation) == animation)
                    && let Some(name) = self.act_name(game, &key, act.number)
                {
                    return name.to_owned();
                }
            }
        }
        let attack = data
            .scripts
            .iter()
            .flat_map(|script| &script.functions)
            .flat_map(|function| &function.attacks)
            .find(|attack| u64::from(attack.animation) == animation);
        match attack {
            Some(attack) if attack.goal.contains("Combo") => "Combo attack".into(),
            Some(_) => "Attack".into(),
            None if animation == 0 => "Idle".into(),
            None => "Animation".into(),
        }
    }

    pub(super) fn behavior_line(
        &self,
        title: Title,
        script_index: usize,
        text: &str,
        attack: Option<u32>,
    ) -> String {
        let Some(data) = self.current(title) else {
            return text.into();
        };
        let game = self.context().game;
        if let Some(animation) = attack {
            return self.attack_label(game, &data, u64::from(animation));
        }
        if let Some((number, rest)) = text.strip_prefix("Act ").and_then(|s| s.split_once(' '))
            && let Ok(act) = number.parse::<u32>()
        {
            let key = self.act_key(game, &data, data.scripts[script_index].battle_id);
            if let Some(name) = self.act_name(game, &key, act) {
                return format!("{name} · Act {act:02} {rest}");
            }
        }
        let scope = labels::scope(
            title,
            &data,
            script_index,
            self.inspector
                .ai
                .function
                .or_else(|| data.scripts[script_index].activate()),
        );
        self.named_text(&scope, text)
    }

    pub(super) fn acts_view(
        &mut self,
        context: FeatureContext,
        source: ScriptRef<'_>,
        function_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "viewer3d")]
        self.ensure_thumbnails(cx);
        let ScriptRef { title, data, .. } = source;
        let script = source.get();
        let key = self.act_key(context.game, data, script.battle_id);
        let mut view = row().p_2().gap_2().flex_wrap();
        for act in &script.acts {
            let number = act.number;
            if let Some(editor) = self.act_editor(context, &key, number, window, cx) {
                view = view.child(editor);
                continue;
            }
            let chain = act
                .attacks
                .first()
                .map(|attack| u64::from(attack.animation))
                .into_iter()
                .collect();
            view = view.child(
                self.act_tile(
                    title,
                    data,
                    tiles::Tile {
                        id: format!("act-list-{number}"),
                        label: format!("Act {number}"),
                        probability: None,
                        preview: act
                            .attacks
                            .iter()
                            .map(|attack| u64::from(attack.animation))
                            .collect(),
                        fallback: act_fallback(script, act),
                        ambiguous: true,
                        play: Some(InspectorAction::PlayAct(number)),
                        chain,
                        selected: act.function == function_index,
                        follows: false,
                        select: InspectorAction::Function(act.function),
                        name: Some((key.clone(), number)),
                        scale: 1.,
                    },
                    cx,
                ),
            );
        }
        if script.acts.is_empty() {
            view = view.child(muted("This script defines no ActNN functions."));
        }
        let scroll = self
            .ui
            .scrolls
            .entry(format!("inspector-acts-{title:?}"))
            .or_default()
            .clone();
        div()
            .id(SharedString::from(format!("inspector-acts-{title:?}")))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .vertical_scrollbar(&scroll)
            .child(view)
            .into_any_element()
    }

    fn timeline_animation_list(
        &mut self,
        title: Title,
        data: &Arc<EnemyData>,
        tae: &veyveytool_inspector::Tae,
        attacks: &BTreeMap<u32, Vec<(u32, u32)>>,
        narrow: bool,
        cx: &Context<Self>,
    ) -> Div {
        let flavor = tae.flavor;
        let mut list = column();
        for anim in &tae.animations {
            let used = attacks.get(&(anim.id as u32));
            if self.inspector.playback.attacks_only && used.is_none() && !attacks.is_empty() {
                continue;
            }
            let id = anim.id;
            let selected = self.inspector.playback.animation == Some(id);
            let notes = self
                .inspector
                .notes
                .book
                .about(
                    title.short(),
                    &NoteTarget::Attack {
                        chr: data.enemy.chr,
                        animation: id as u32,
                    },
                )
                .filter(|note| note.in_encounter(&data.enemy.key()))
                .count();
            list = list.child(
                div()
                    .id(SharedString::from(format!("anim-{id}")))
                    .flex_shrink_0()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
                    .cursor_pointer()
                    .when(selected, |s| s.bg(rgb(HOVER)))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.inspector_action(InspectorAction::Animation(id), window, cx)
                    }))
                    .child(
                        row()
                            .gap_1()
                            .child(
                                row()
                                    .gap_1()
                                    .items_center()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        label(if used.is_some() {
                                            self.attack_label(self.context().game, data, id)
                                        } else {
                                            anim.name(flavor)
                                        })
                                        .text_size(px(12.))
                                        .truncate(),
                                    )
                                    .children(used.map(|_| {
                                        muted(format!("· {}", anim.name(flavor)))
                                            .text_size(px(10.))
                                            .flex_shrink_0()
                                    })),
                            )
                            .when(notes > 0, |r| {
                                r.child(muted(format!("{notes} ✎")).text_size(px(11.)))
                            })
                            .child(
                                muted(format!("{:.1}s", anim.active_length(flavor)))
                                    .text_size(px(11.)),
                            ),
                    )
                    .children(used.map(|acts| {
                        muted(format!(
                            "acts {}",
                            acts.iter()
                                .map(|(_, a)| a.to_string())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ))
                        .text_size(px(10.))
                        .text_color(rgb(MUTED))
                    })),
            );
        }
        let list_scroll = self
            .ui
            .scrolls
            .entry(format!("inspector-anims-{title:?}"))
            .or_default()
            .clone();
        column()
            .when(narrow, |d| d.w_full().h(px(100.)).border_b_1())
            .when(!narrow, |d| d.w(px(190.)).h_full().border_r_1())
            .flex_shrink_0()
            .border_color(rgb(DIVIDER))
            .child(
                row()
                    .flex_shrink_0()
                    .gap_1()
                    .p_1()
                    .child(
                        self.chip(
                            "anims-attacks",
                            "AI attacks",
                            InspectorAction::AttacksOnly(true),
                            self.inspector.playback.attacks_only,
                            cx,
                        )
                        .xsmall(),
                    )
                    .child(
                        self.chip(
                            "anims-all",
                            "All",
                            InspectorAction::AttacksOnly(false),
                            !self.inspector.playback.attacks_only,
                            cx,
                        )
                        .xsmall(),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("inspector-anim-list-{title:?}")))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&list_scroll)
                    .vertical_scrollbar(&list_scroll)
                    .child(list),
            )
    }

    fn timeline_header(&self, clip: &Clip<'_>, chr: u32, cx: &Context<Self>) -> Div {
        let Clip {
            anim,
            flavor,
            playhead,
            ..
        } = *clip;
        let total_frames = clip.total_frames();
        let frame = (playhead * 30.).round() as u32;
        let animation = anim.id as u32;
        let playing = self.inspector.playback.playing.is_some();
        row()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap_2()
            .p_2()
            .border_b_1()
            .border_color(rgb(DIVIDER))
            .child(
                card_title(anim.name(flavor))
                    .text_size(px(12.))
                    .text_color(rgb(MUTED))
                    .whitespace_nowrap()
                    .flex_shrink_0(),
            )
            .child(
                muted(format!("frame {frame}/{total_frames} · {playhead:.2}s"))
                    .text_size(px(12.))
                    .whitespace_nowrap()
                    .flex_shrink_0(),
            )
            .child(div().flex_1())
            .child(
                row()
                    .flex_wrap()
                    .gap_1()
                    .items_center()
                    .child(
                        self.chip(
                            "anim-play",
                            if playing { "Pause" } else { "Play" },
                            if playing {
                                InspectorAction::Pause
                            } else {
                                InspectorAction::Play
                            },
                            playing,
                            cx,
                        )
                        .flex_shrink_0(),
                    )
                    .child(
                        self.chip(
                            "anim-back",
                            "−1f",
                            InspectorAction::Seek(playhead - 1. / 30.),
                            false,
                            cx,
                        )
                        .xsmall()
                        .flex_shrink_0()
                        .tooltip("Previous frame"),
                    )
                    .child(
                        self.chip(
                            "anim-fwd",
                            "+1f",
                            InspectorAction::Seek(playhead + 1. / 30.),
                            false,
                            cx,
                        )
                        .xsmall()
                        .flex_shrink_0()
                        .tooltip("Next frame"),
                    )
                    .child(
                        self.button(
                            "anim-note",
                            "Note",
                            Action::Inspector(InspectorAction::NewNote(vec![
                                NoteTarget::Boss { chr },
                                NoteTarget::Attack { chr, animation },
                            ])),
                            true,
                            cx,
                        )
                        .xsmall()
                        .flex_shrink_0()
                        .tooltip("Note this attack"),
                    ),
            )
    }

    pub(super) fn timeline_view(
        &mut self,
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
        let Some(tae) = data.tae.as_ref() else {
            return column()
                .p_4()
                .children(data.notes.iter().map(|n| muted(n.clone())))
                .into_any_element();
        };
        let attacks = data.attacks();
        let flavor = tae.flavor;
        let bounds = self
            .ui
            .bounds
            .entry(format!("inspector-timeline-{title:?}"))
            .or_default()
            .clone();
        let narrow = f32::from(bounds.get().size.width) < 580.;
        let this = cx.entity().downgrade();
        let layout = row()
            .size_full()
            .when(narrow, |d| d.flex_col())
            .on_prepaint(move |current, _, cx| {
                bounds.set(current);
                if (f32::from(current.size.width) < 580.) != narrow {
                    cx.defer(move |cx| {
                        let _ = this.update(cx, |_, cx| cx.notify());
                    });
                }
            });
        let list = self.timeline_animation_list(title, &data, tae, &attacks, narrow, cx);
        let Some(anim) = self
            .inspector
            .playback
            .animation
            .and_then(|id| tae.animations.iter().find(|a| a.id == id))
        else {
            return layout
                .child(list)
                .child(column().p_4().child(muted("Pick an animation")))
                .into_any_element();
        };
        let length = anim.active_length(flavor).max(0.1);
        // Without event times (Dark Souls II) the 3D view's clip length
        // drives playback.
        if length > 0.2 {
            self.tick_playback(length, window);
        }
        let clip = Clip {
            anim,
            flavor,
            length,
            playhead: self.inspector.playback.playhead,
        };
        let timeline = timeline_lanes(&clip);
        let header = self.timeline_header(&clip, data.enemy.chr, cx);
        let used = attacks
            .get(&(anim.id as u32))
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let used_text = format_used_by(used);
        let table = timeline_event_table(anim, flavor);
        let scroll = self
            .ui
            .scrolls
            .entry(format!("inspector-timeline-{title:?}"))
            .or_default()
            .clone();
        let lane_scroll = self
            .ui
            .scrolls
            .entry(format!("inspector-lanes-{title:?}"))
            .or_default()
            .clone();
        layout
            .child(list)
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .when(narrow, |d| d.w_full())
                    .when(!narrow, |d| d.h_full())
                    .child(header)
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "inspector-timeline-body-{title:?}"
                            )))
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .vertical_scrollbar(&scroll)
                            .child(
                                div()
                                    .id("attack-timeline-lanes")
                                    .w_full()
                                    .overflow_x_scroll()
                                    .track_scroll(&lane_scroll)
                                    .horizontal_scrollbar(&lane_scroll)
                                    .child(timeline),
                            )
                            .child(
                                muted(used_text)
                                    .px_2()
                                    .pb_1()
                                    .text_size(px(11.))
                                    .text_color(rgb(ATTACK)),
                            )
                            .child(table),
                    ),
            )
            .into_any_element()
    }
}

/// What an act does when it has no preview to show: its first attack, else
/// the first goal it queues that reads as plain English.
fn act_fallback(script: &veyveytool_inspector::Script, act: &veyveytool_inspector::Act) -> String {
    use veyveytool_inspector::fight::{Step, human};
    if let Some(attack) = act.attacks.first() {
        return Step::from_goal(&attack.goal, Some(f64::from(attack.animation)), &[])
            .preview_label();
    }
    script.functions[act.function]
        .graph
        .blocks
        .iter()
        .flat_map(|block| &block.stmts)
        .filter(|stmt| stmt.text.contains(":AddSubGoal(") || stmt.text.contains(":AddTopGoal("))
        .find_map(|stmt| human::statement(&stmt.text, None, &Default::default()))
        .unwrap_or_else(|| "Wait".into())
}

/// At most six intervals remain readable at the lane's minimum width.
fn timeline_tick_frames(total_frames: u32) -> u32 {
    total_frames.div_ceil(6).div_ceil(10).max(1) * 10
}

/// The selected animation at the playhead.
struct Clip<'a> {
    anim: &'a veyveytool_inspector::Animation,
    flavor: Flavor,
    /// Seconds shown on the timeline.
    length: f32,
    playhead: f32,
}

impl Clip<'_> {
    fn total_frames(&self) -> u32 {
        (self.length * 30.).ceil() as u32
    }
}

fn format_used_by(used: &[(u32, u32)]) -> String {
    if used.is_empty() {
        "Not queued directly by the AI scripts".to_owned()
    } else {
        format!(
            "Used by {}",
            used.iter()
                .map(|(b, a)| format!("battle {b} act {a}"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

fn timeline_lanes(clip: &Clip<'_>) -> Div {
    let Clip {
        anim,
        flavor,
        length,
        playhead,
    } = *clip;
    let total_frames = clip.total_frames();
    let mut lanes: BTreeMap<Category, Vec<(f32, f32, String, bool)>> = BTreeMap::new();
    for event in &anim.events {
        let (label_text, category) = veyveytool_inspector::describe(event, flavor);
        if matches!(category, Category::Sound | Category::Effect) {
            continue;
        }
        let end = if event.end > 1000. {
            length
        } else {
            event.end.min(length)
        };
        let active = event.start <= playhead && playhead <= end;
        lanes
            .entry(category)
            .or_default()
            .push((event.start, end, label_text, active));
    }
    let mut timeline = column().min_w(px(360.)).gap_1().p_2();
    let tick_frames = timeline_tick_frames(total_frames);
    let mut ruler = div().relative().h(px(16.)).w_full();
    for f in (0..=total_frames).step_by(tick_frames as usize) {
        ruler = ruler.child(
            div()
                .absolute()
                .left(relative(f as f32 / 30. / length))
                .text_size(px(9.))
                .text_color(rgb(MUTED))
                .child(format!("{f}")),
        );
    }
    timeline = timeline.child(
        row()
            .child(div().w(px(110.)).flex_shrink_0())
            .child(div().flex_1().min_w(px(220.)).child(ruler)),
    );
    for (category, events) in &lanes {
        let color = category_color(*category);
        let mut lane = div()
            .relative()
            .h(px(22.))
            .w_full()
            .bg(rgb(0x121216))
            .rounded_sm();
        for (start, end, text, active) in events {
            let width = ((end - start) / length).max(0.006);
            lane = lane.child(
                div()
                    .absolute()
                    .top(px(2.))
                    .h(px(18.))
                    .left(relative(start / length))
                    .w(relative(width))
                    .bg(rgba((color << 8) | if *active { 0xff } else { 0x90 }))
                    .rounded_sm()
                    .overflow_hidden()
                    .px_1()
                    .text_size(px(9.5))
                    .whitespace_nowrap()
                    .text_color(rgb(0x0b0b0e))
                    .child(text.clone()),
            );
        }
        lane = lane.child(
            div()
                .absolute()
                .top_0()
                .h_full()
                .w(px(2.))
                .left(relative(playhead / length))
                .bg(rgb(TEXT)),
        );
        timeline = timeline.child(
            row()
                .gap_2()
                .child(
                    label(category.label())
                        .w(px(110.))
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .text_size(px(11.))
                        .text_color(rgb(color)),
                )
                .child(div().flex_1().min_w(px(220.)).child(lane)),
        );
    }
    timeline
}

fn timeline_event_table(anim: &veyveytool_inspector::Animation, flavor: Flavor) -> Div {
    let mut table = column().px_2().pb_2();
    for event in &anim.events {
        let (text, category) = veyveytool_inspector::describe(event, flavor);
        if matches!(
            category,
            Category::Sound | Category::Effect | Category::Other
        ) {
            continue;
        }
        let end = if event.end > 1000. {
            "∞".to_owned()
        } else {
            format!("{}", (event.end * 30.).round())
        };
        table = table.child(
            row()
                .gap_2()
                .child(
                    muted(format!("f{}–{end}", (event.start * 30.).round()))
                        .w(px(72.))
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .text_size(px(11.)),
                )
                .child(
                    div()
                        .w(px(8.))
                        .h(px(8.))
                        .rounded_full()
                        .bg(rgb(category_color(category))),
                )
                .child(label(text).text_size(px(11.))),
        );
    }
    table
}

#[cfg(test)]
mod tests {
    use super::{act_fallback, format_used_by, timeline_tick_frames};
    use veyveytool_inspector::luadec::{Attack, Block, Exit, FunctionView, Graph, Stmt};
    use veyveytool_inspector::{Act, Script};

    #[test]
    fn act_fallback_prefers_an_attack_then_a_queued_goal() {
        let script = |text: &str| Script {
            battle_id: 1,
            binder: String::new(),
            file: String::new(),
            functions: vec![FunctionView {
                name: "Act01".into(),
                params: vec![],
                line: 0,
                depth: 1,
                attacks: vec![],
                graph: Graph {
                    blocks: vec![Block {
                        id: 0,
                        start: 0,
                        end: 0,
                        stmts: vec![Stmt {
                            text: text.into(),
                            attacks: vec![],
                        }],
                        exit: Exit::Return,
                    }],
                },
            }],
            acts: vec![],
            error: None,
        };
        let act = |attacks| Act {
            number: 1,
            function: 0,
            attacks,
        };
        let queued = "goal:AddSubGoal(GOAL_COMMON_SidewayMove, 3, TARGET_ENE_0, 1)";
        assert_ne!(act_fallback(&script(queued), &act(vec![])), "Wait");
        assert_eq!(act_fallback(&script("local x = 1"), &act(vec![])), "Wait");
        let attack = Attack {
            animation: 3021,
            goal: "GOAL_COMMON_AttackTunableSpin".into(),
        };
        assert_eq!(act_fallback(&script(queued), &act(vec![attack])), "Attack");
    }

    #[test]
    fn timeline_tick_frames_rounds_to_readable_tens() {
        assert_eq!(timeline_tick_frames(0), 10);
        assert_eq!(timeline_tick_frames(30), 10);
        assert_eq!(timeline_tick_frames(60), 10);
        assert_eq!(timeline_tick_frames(61), 20);
        assert_eq!(timeline_tick_frames(180), 30);
    }

    #[test]
    fn format_used_by_handles_empty_and_multiple_acts() {
        assert_eq!(format_used_by(&[]), "Not queued directly by the AI scripts");
        assert_eq!(
            format_used_by(&[(224000, 1), (224000, 4)]),
            "Used by battle 224000 act 1, battle 224000 act 4"
        );
    }
}
