//! The selected attack: when it can hit, be parried or cancelled, on lanes to
//! drag the playhead along, then what else is known about it.
use super::tiles::Mark;
use super::*;
use std::{cell::Cell, rc::Rc};
use veyveytool_inspector::fight::Step;

const LANE_NAME: f32 = 92.;
const LANE: f32 = 14.;
/// Lanes with the space between them.
const LANE_STEP: f32 = 22.;
const RULER: f32 = 18.;
/// Frames per second the games count in.
const FRAMES: f32 = 30.;

/// The selected animation at the playhead.
struct Clip<'a> {
    anim: &'a veyveytool_inspector::Animation,
    flavor: Flavor,
    /// Seconds shown on the timeline.
    length: f32,
    playhead: f32,
}

/// An event on its lane.
struct Bar {
    start: f32,
    end: f32,
    text: String,
}

fn frames(seconds: f32) -> u32 {
    (seconds * FRAMES).round().max(0.) as u32
}

/// Seconds between the marks of the ruler: at most six fit.
fn ruler_step(length: f32) -> f32 {
    [0.25, 0.5, 1., 2., 5., 10.]
        .into_iter()
        .find(|step| length / step <= 6.)
        .unwrap_or(30.)
}

/// The lanes worth reading, in a fixed order. What only the event list shows
/// (sounds, effects, helpers) is left out.
fn lanes(clip: &Clip<'_>) -> BTreeMap<Category, Vec<Bar>> {
    let mut lanes: BTreeMap<Category, Vec<Bar>> = BTreeMap::new();
    for event in &clip.anim.events {
        let (text, category) = veyveytool_inspector::describe(event, clip.flavor);
        if matches!(
            category,
            Category::Sound | Category::Effect | Category::Other
        ) {
            continue;
        }
        let end = if event.end > 1000. {
            clip.length
        } else {
            event.end.min(clip.length)
        };
        if event.start < clip.length {
            lanes.entry(category).or_default().push(Bar {
                start: event.start,
                end,
                text,
            });
        }
    }
    lanes
}

/// When the attack can first hit.
fn first_hit(clip: &Clip<'_>) -> Option<f32> {
    let events = clip.anim.events.iter();
    events
        .filter(|event| {
            let category = veyveytool_inspector::tae::category(event, clip.flavor);
            matches!(category, Category::Hitbox | Category::Projectile)
        })
        .map(|event| event.start)
        .min_by(f32::total_cmp)
}

/// The second at `x` along lanes from `left` on that are `width` long.
fn second_at(x: f32, left: f32, width: f32, length: f32) -> f32 {
    ((x - left) / width.max(1.)).clamp(0., 1.) * length
}

fn fact(name: &'static str, value: String) -> Div {
    column()
        .flex_1()
        .child(muted(name).text_size(dp(11.)))
        .child(label(value).text_size(dp(14.)))
}

impl Desktop {
    pub(super) fn timeline_view(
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
        let selected = self.inspector.encounters[title].playback.animation;
        let anim = data.tae.as_ref().and_then(|tae| {
            let anim = (tae.animations.iter()).find(|a| Some(a.id) == selected)?;
            Some((anim, tae.flavor))
        });
        let focus = self.inspector.encounters[title].tree.focus;
        let circle = self.circle_beside(context, title, window, cx);
        if anim.is_none() && focus.is_none() {
            let nothing = circle.is_none() && data.tae.is_some();
            return column()
                .p_4()
                .children(nothing.then(|| muted("Pick an attack")))
                .children(circle)
                .into_any_element();
        }
        let clip = anim.map(|(anim, flavor)| {
            let length = anim.active_length(flavor).max(0.1);
            // Without event times (Dark Souls II) the 3D view's clip length
            // drives playback.
            if length > 0.2 {
                self.tick_playback(title, length, window, cx);
            }
            Clip {
                anim,
                flavor,
                length,
                playhead: self.inspector.encounters[title].playback.playhead,
            }
        });
        let scroll = self
            .ui
            .scrolls
            .entry(format!("inspector-timeline-{title:?}"))
            .or_default()
            .clone();
        let mut body = column().gap_4().p_3().children(circle);
        body = body.child(self.attack_heading(context, title, &data, selected, window, cx));
        if let Some(clip) = &clip {
            body = body
                .child(self.transport(title, &data, clip, cx))
                .child(self.timeline_lanes(title, clip, cx))
                .child(self.attack_facts(title, clip))
                .children(self.attack_effects(context.game, &data, clip, cx));
        }
        let detail = self.act_detail(context, title, &data, cx);
        body = body.children(detail);
        if let Some(clip) = &clip {
            body = body
                .child(self.used_by(context.game, title, &data, clip.anim.id, cx))
                .child(self.event_list(title, clip, cx));
        }
        div()
            .id(SharedString::from(format!("inspector-timeline-{title:?}")))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .vertical_scrollbar(&scroll)
            .child(body)
            .into_any_element()
    }

    /// Name, marks and what can be done with the attack.
    fn attack_heading(
        &mut self,
        context: FeatureContext,
        title: Title,
        data: &Arc<EnemyData>,
        animation: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let act = self.inspector.encounters[title].tree.focus;
        let key = self.act_key_of(context.game, title, data);
        let name = act.and_then(|act| {
            let tree = self.inspector.encounters[title].tree.cache.as_ref()?;
            let tree = tree.1.clone()?;
            let index = self.inspector.encounters[title].ai.script;
            let index = index.min(data.scripts.len().checked_sub(1)?);
            let script = ScriptRef { title, data, index };
            let script = self.script_with_acts(script)?;
            Some(self.act_words(script, &tree, &key, act))
        });
        let number = act.map(|act| format!("Act {act}"));
        let can_repeat = self.can_repeat(title);
        let target = self.snapshot.target.as_ref();
        let repeats = act.is_some() && target.and_then(|target| target.repeating_act) == act;
        let heading = (name.clone().or_else(|| number.clone()))
            .or_else(|| animation.map(|id| self.attack_label(title, data, id)))
            .unwrap_or_default();
        let marks = Mark::all_of(data, &animation.into_iter().collect::<Vec<_>>());
        let mut out = column().gap_2().child(
            row()
                .gap_2()
                .items_center()
                .child(
                    label(heading)
                        .text_size(dp(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate(),
                )
                .children(
                    name.and(number)
                        .map(|number| muted(number).text_size(dp(12.)).flex_shrink_0()),
                )
                .child(div().flex_1())
                .children(act.map(|act| {
                    self.icon_button(
                        "attack-name",
                        "edit",
                        "Name",
                        Action::EditAct(context.game, key.clone(), act),
                        true,
                        cx,
                    )
                    .small()
                }))
                .children(act.filter(|_| can_repeat).map(|act| {
                    self.icon_button(
                        "attack-repeat",
                        "repeat",
                        "Repeat in game: the enemy you target does this over and over",
                        Action::RepeatAct((!repeats).then_some(act)),
                        true,
                        cx,
                    )
                    .small()
                    .selected(repeats)
                }))
                .children(animation.map(|animation| {
                    let chr = data.enemy.chr;
                    let animation = animation as u32;
                    self.icon_button(
                        "attack-note",
                        "add",
                        "New note about this attack",
                        Action::Inspector(
                            EncounterAction::NewNote(vec![
                                NoteTarget::Boss { chr },
                                NoteTarget::Attack { chr, animation },
                            ])
                            .of(title),
                        ),
                        true,
                        cx,
                    )
                    .small()
                })),
        );
        if !marks.is_empty() {
            out = out.child(row().gap_3().children(marks.into_iter().map(|mark| {
                row()
                    .gap_1p5()
                    .child(mark.dot(dp(8.)))
                    .child(muted(mark.label()).text_size(dp(12.)))
            })));
        }
        if let Some(act) = act {
            out = out.children(self.act_editor(context, &key, act, window, cx));
        }
        out
    }

    /// Play, frame by frame, and the animations of the chain it belongs to.
    fn transport(
        &self,
        title: Title,
        data: &Arc<EnemyData>,
        clip: &Clip<'_>,
        cx: &Context<Self>,
    ) -> Div {
        let playback = &self.inspector.encounters[title].playback;
        let playing = playback.playing.is_some();
        let step = |frames: f32| EncounterAction::Seek(clip.playhead + frames / FRAMES).of(title);
        let chain: Vec<u64> = (playback.chain.iter().copied())
            .chain([clip.anim.id])
            .chain(playback.sequence.iter().copied())
            .collect();
        let button = |id, glyph, tip, action| {
            self.icon_button(id, glyph, tip, Action::Inspector(action), true, cx)
                .small()
        };
        let mut controls = row()
            .gap_1()
            .items_center()
            .child(if playing {
                button(
                    "attack-pause",
                    "pause",
                    "Pause",
                    EncounterAction::Pause.of(title),
                )
            } else {
                button(
                    "attack-play",
                    "play",
                    "Play",
                    EncounterAction::Play.of(title),
                )
            })
            .child(
                self.chip("attack-back", "−1", step(-1.), false, cx)
                    .tooltip("Previous frame"),
            )
            .child(
                self.chip("attack-on", "+1", step(1.), false, cx)
                    .tooltip("Next frame"),
            )
            .child(
                muted(format!(
                    "frame {} of {}",
                    frames(clip.playhead),
                    frames(clip.length)
                ))
                .text_size(dp(12.))
                .px_1(),
            )
            .child(div().flex_1())
            .child(muted(format!("a{}", clip.anim.id)).text_size(dp(11.)));
        #[cfg(feature = "viewer3d")]
        {
            controls = controls.child(self.copy_gif_icon(title, "attack-gif", chain.clone(), cx));
        }
        let several = chain.len() > 1;
        controls = controls.min_w_0();
        column().gap_2().child(controls).when(several, |c| {
            c.child(
                row()
                    .gap_1()
                    .flex_wrap()
                    .children(chain.into_iter().enumerate().map(|(index, id)| {
                        self.chip(
                            format!("attack-chain-{index}"),
                            format!("{} a{id}", self.attack_label(title, data, id)),
                            EncounterAction::Animation(id).of(title),
                            index == playback.chain.len(),
                            cx,
                        )
                        .xsmall()
                    })),
            )
        })
    }

    /// Moves the playhead to the pointer and holds it there.
    fn scrub(&mut self, title: Title, x: Pixels, bounds: Bounds<Pixels>, length: f32) {
        let playback = &mut self.inspector.encounters[title].playback;
        playback.playhead = second_at(
            f32::from(x),
            f32::from(bounds.left()),
            f32::from(bounds.size.width),
            length,
        );
        playback.playing = None;
    }

    fn timeline_lanes(&self, title: Title, clip: &Clip<'_>, cx: &Context<Self>) -> Div {
        let length = clip.length;
        let lanes = lanes(clip);
        let height = RULER + lanes.len() as f32 * LANE_STEP;
        let mut names = column().w(dp(LANE_NAME)).flex_shrink_0().pt(dp(RULER));
        let bounds = Rc::new(Cell::new(Bounds::default()));
        let (painted, pressed, moved) = (bounds.clone(), bounds.clone(), bounds);
        let mut tracks = div()
            .id(SharedString::from(format!("attack-lanes-{title:?}")))
            .relative()
            .flex_1()
            .min_w_0()
            .h(dp(height))
            .cursor_pointer()
            .on_prepaint(move |bounds, _, _| painted.set(bounds))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    this.scrub(title, e.position.x, pressed.get(), length);
                    this.inspector.encounters[title].playback.scrubbing = true;
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        let step = ruler_step(length);
        for mark in 0..=(length / step) as u32 {
            let second = mark as f32 * step;
            // The last one would stick out.
            if second > length * 0.95 {
                break;
            }
            tracks = tracks.child(
                muted(format!("{second} s"))
                    .absolute()
                    .left(relative(second / length))
                    .text_size(dp(10.)),
            );
        }
        for (index, (category, bars)) in lanes.iter().enumerate() {
            let color = category_color(*category);
            names = names.child(
                muted(category.label())
                    .h(dp(LANE_STEP))
                    .line_height(dp(LANE_STEP))
                    .text_size(dp(12.))
                    .whitespace_nowrap(),
            );
            let mut lane = div()
                .absolute()
                .left_0()
                .w_full()
                .top(dp(RULER
                    + index as f32 * LANE_STEP
                    + (LANE_STEP - LANE) / 2.))
                .h(dp(LANE))
                .rounded(dp(4.))
                .bg(SURFACE.rgb());
            for (at, bar) in bars.iter().enumerate() {
                let active = bar.start <= clip.playhead && clip.playhead <= bar.end;
                let tooltip = format!(
                    "{} · frames {} to {}",
                    bar.text,
                    frames(bar.start),
                    frames(bar.end)
                );
                lane = lane.child(
                    div()
                        .id(SharedString::from(format!("bar-{index}-{at}")))
                        .absolute()
                        .left(relative(bar.start / length))
                        .w(relative((bar.end - bar.start) / length))
                        .min_w(dp(3.))
                        .h_full()
                        .rounded(dp(3.))
                        .bg(rgba((color << 8) | if active { 0xff } else { 0xa0 }))
                        .tooltip(move |window, cx| {
                            crate::app::widgets::tip(tooltip.clone(), window, cx)
                        }),
                );
            }
            tracks = tracks.child(lane);
        }
        let playhead = relative(clip.playhead / length);
        tracks = tracks
            .child(
                div()
                    .absolute()
                    .left(playhead)
                    .top(dp(RULER - 6.))
                    .bottom_0()
                    .w(dp(2.))
                    .bg(TEXT.rgb()),
            )
            .child(
                div()
                    .absolute()
                    .left(playhead)
                    .top(dp(RULER - 10.))
                    .ml(dp(-4.))
                    .size(dp(10.))
                    .rounded_full()
                    .bg(TEXT.rgb()),
            );
        let scrubbing = self.inspector.encounters[title].playback.scrubbing;
        row()
            .items_start()
            .child(names)
            .child(tracks)
            // The pointer may leave the lanes while it drags.
            .when(scrubbing, |lanes| {
                lanes.child(self.scrub_listener(title, moved, length, cx))
            })
    }

    /// Follows the pointer anywhere in the window until the button is up.
    fn scrub_listener(
        &self,
        title: Title,
        lanes: Rc<Cell<Bounds<Pixels>>>,
        length: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let desktop = cx.entity().downgrade();
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                window.on_mouse_event({
                    let desktop = desktop.clone();
                    move |e: &MouseMoveEvent, _, _, cx| {
                        let held = e.pressed_button == Some(MouseButton::Left);
                        let _ = desktop.update(cx, |this, cx| {
                            if held {
                                this.scrub(title, e.position.x, lanes.get(), length);
                            } else {
                                this.inspector.encounters[title].playback.scrubbing = false;
                            }
                            cx.notify();
                        });
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                    let _ = desktop.update(cx, |this, cx| {
                        this.inspector.encounters[title].playback.scrubbing = false;
                        cx.notify();
                    });
                });
            },
        )
        .absolute()
        .size_0()
    }

    fn attack_facts(&self, title: Title, clip: &Clip<'_>) -> Div {
        let encounter = &self.inspector.encounters[title];
        let closes_in = (encounter.tree.focus)
            .zip(
                encounter
                    .tree
                    .cache
                    .as_ref()
                    .and_then(|(_, tree)| tree.as_ref()),
            )
            .and_then(|(act, tree)| {
                let plan = tree.acts.get(&act)?.plan.first()?;
                plan.steps.iter().find_map(|step| match step {
                    Step::Approach { stop, .. } => *stop,
                    _ => None,
                })
            });
        row()
            .items_start()
            .gap_2()
            .children(first_hit(clip).map(|at| fact("Hits after", format!("{at:.2} s"))))
            .child(fact("Length", format!("{:.2} s", clip.length)))
            .children(closes_in.map(|distance| {
                let distance = veyveytool_inspector::fight::expr::num(distance);
                fact("Closes in to", format!("{distance} m"))
            }))
    }

    /// The special effects the attack starts, to name them.
    fn attack_effects(
        &self,
        game: Game,
        data: &EnemyData,
        clip: &Clip<'_>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let effects = data.effects_of(clip.anim);
        (!effects.is_empty()).then(|| {
            let rows = effects.into_iter().map(|id| {
                self.effect_name(game, id, format!("attack-effect-{id}"), cx)
                    .text_size(dp(12.))
            });
            tree::detail::section("Special effects").children(rows)
        })
    }

    /// The acts that use an animation the chart has no act selected for.
    fn used_by(
        &self,
        game: Game,
        title: Title,
        data: &Arc<EnemyData>,
        animation: u64,
        cx: &Context<Self>,
    ) -> Div {
        let attacks = data.attacks();
        let mut acts: Vec<u32> = (attacks.get(&(animation as u32)).into_iter().flatten())
            .map(|(_, act)| *act)
            .collect();
        acts.sort_unstable();
        acts.dedup();
        let focus = self.inspector.encounters[title].tree.focus;
        acts.retain(|act| Some(*act) != focus);
        let key = self.act_key_of(game, title, data);
        row().gap_1().flex_wrap().when(!acts.is_empty(), |row| {
            row.child(muted("Also in").text_size(dp(12.)))
                .children(acts.into_iter().map(|act| {
                    let name = self.act_name(game, &key, act);
                    self.chip(
                        format!("used-by-{act}"),
                        name.map_or_else(|| format!("Act {act}"), str::to_owned),
                        EncounterAction::FocusAct(Some(act)).of(title),
                        false,
                        cx,
                    )
                    .xsmall()
                }))
        })
    }

    /// Every event of the animation, folded away until asked for.
    fn event_list(&self, title: Title, clip: &Clip<'_>, cx: &Context<Self>) -> Div {
        let open = self.inspector.encounters[title].playback.events_open;
        let mut list = column().gap_1().child(
            row().child(
                self.chip(
                    "attack-events",
                    format!("Events · {}", clip.anim.events.len()),
                    EncounterAction::ShowEvents(!open).of(title),
                    open,
                    cx,
                )
                .xsmall()
                .dropdown_caret(true),
            ),
        );
        if !open {
            return list;
        }
        for event in &clip.anim.events {
            let (text, category) = veyveytool_inspector::describe(event, clip.flavor);
            let end = if event.end > 1000. {
                "end".to_owned()
            } else {
                frames(event.end).to_string()
            };
            list = list.child(
                row()
                    .gap_2()
                    .child(
                        muted(format!("{} to {end}", frames(event.start)))
                            .w(dp(72.))
                            .flex_shrink_0()
                            .text_size(dp(11.)),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .size(dp(8.))
                            .rounded_full()
                            .bg(rgb(category_color(category))),
                    )
                    .child(label(text).text_size(dp(11.)).truncate()),
            );
        }
        list
    }

    /// The act names' key of the script the chart shows.
    fn act_key_of(&self, game: Game, title: Title, data: &Arc<EnemyData>) -> String {
        let index = self.inspector.encounters[title].ai.script;
        let script = data.scripts.get(index).or_else(|| data.scripts.first());
        self.act_key(game, data, script.map_or(0, |script| script.battle_id))
    }
}

#[cfg(test)]
mod tests {
    use super::{Category, Clip, Flavor, first_hit, lanes, ruler_step, second_at};
    use veyveytool_inspector::{Animation, Event};

    #[test]
    fn dragging_past_the_ends_stays_on_the_timeline() {
        assert_eq!(second_at(150., 100., 200., 4.), 1.);
        assert_eq!(second_at(0., 100., 200., 4.), 0.);
        assert_eq!(second_at(900., 100., 200., 4.), 4.);
        assert_eq!(second_at(100., 100., 0., 4.), 0.);
    }

    #[test]
    fn the_ruler_never_gets_crowded() {
        for length in [0.1, 0.9, 1.6, 3.3, 7., 25., 59., 170.] {
            assert!(length / ruler_step(length) <= 6., "{length}");
        }
        assert_eq!(ruler_step(3.3), 1.);
    }

    #[test]
    fn lanes_leave_out_noise_and_end_with_the_clip() {
        let event = |kind, start, end| Event {
            kind,
            start,
            end,
            params: 5i32.to_le_bytes().as_slice().into(),
            place: 0,
        };
        let anim = Animation {
            id: 3000,
            motion: 3000,
            events: vec![
                event(128, 0., 1.),
                event(224, 0., 1e6),
                event(2, 1.5, 1.6),
                event(1, 0.9, 1.1),
                event(1, 8., 9.),
            ],
        };
        let clip = Clip {
            anim: &anim,
            flavor: Flavor::Ds3,
            length: 3.,
            playhead: 0.,
        };
        let lanes = lanes(&clip);
        let shown: Vec<_> = lanes.iter().map(|(c, bars)| (*c, bars.len())).collect();
        let expected = [
            (Category::Hitbox, 1),
            (Category::Projectile, 1),
            (Category::Movement, 1),
        ];
        assert_eq!(shown, expected);
        assert_eq!(lanes[&Category::Movement][0].end, 3.);
        assert_eq!(first_hit(&clip), Some(0.9));
    }
}
