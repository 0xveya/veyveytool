//! Recorded tries of an attack, replayed in 3D with the whole combo that each was a part of,
//! or combos that went the same way.
use super::{
    film::Film,
    map::Leg,
    replies::{Tries, tries_of},
    single::{BLOW, hit_mark, stretch},
    strats::{Moment, Spot},
    *,
};
use crate::app::{
    inspector::{Bodies, Motion},
    stage::Pose,
};
use gpui::component::tooltip::Tooltip;
use std::path::PathBuf;
use veyveytool_core::fights::attacks::{
    recap::{self, Recap, Recorded},
    replies::During,
    single::{Single, Try, What},
};
use veyveytool_fights::{
    contact::PLAYER,
    movement::Movement,
    record::{self, Kind, Thing},
};
use veyveytool_inspector::model::{Camera, Overlay};

mod combos;
mod compare;
mod plan;
mod scene;
mod versions;
pub(super) use combos::Played;
use compare::Compared;
use scene::{Colors, Recording, Scene};
use versions::Wanted;

const SECOND: f32 = 10_000_000.;

fn seconds(from: Ticks, until: Ticks) -> f32 {
    (until as f64 - from as f64) as f32 / SECOND
}

/// Some tries of an attack, one of which is shown.
pub(super) struct Replay {
    tries: Vec<Recorded>,
    place: usize,
    /// Whether they are those that are chosen in the table.
    is_chosen: bool,
    /// The one that was read last, which stays until the next one is there.
    read: Option<(Recorded, Result<Arc<Take>, String>)>,
    compared: Option<Compared>,
}

/// A try that was read.
struct Take {
    recap: Recap,
    scene: Scene,
}

/// What it takes to read a try.
struct Job {
    which: Recorded,
    param: u32,
    fights: &'static Fights,
    /// Where everyone was.
    file: PathBuf,
    book: Arc<Book>,
    lists: Arc<Vec<Attacks>>,
    outcomes: Arc<Outcomes>,
    motion: Motion,
    camera: Camera,
}

impl Job {
    fn read(&self, bodies: &mut Bodies) -> anyhow::Result<Take> {
        let known = (&self.lists[..], &*self.outcomes);
        let recap = recap::recap(&self.book, known, self.which);
        let recap = recap.context("The fight is gone")?;
        let things = self.fights.projectiles(self.which.fight)?;
        let shots = things.iter().filter_map(|timed| match timed.event {
            record::Event::Thing(Thing {
                number,
                kind: Kind::Projectile,
                model,
                owner,
                ..
            }) if owner != Some(PLAYER) => Some((number, model)),
            _ => None,
        });
        let recorded = Recording {
            file: &self.file,
            shots: shots.collect(),
            recap: &recap,
            follows: self.which.last.is_some(),
            versions: self.versions(&recap),
        };
        let bodies = (bodies, self.param);
        let scene = Scene::new(bodies, &self.motion, recorded, self.camera)?;
        Ok(Take { recap, scene })
    }

    /// The other versions of the attack that the try is about.
    fn versions(&self, recap: &Recap) -> Vec<Wanted> {
        let mut attacks = recap.attacks.iter();
        let attack = attacks.find(|attack| attack.is_it && self.which.last.is_none());
        let list = self.lists.iter().find(|list| list.param == self.param);
        let versions = attack.zip(list).into_iter().flat_map(|(attack, list)| {
            let versions = list.singles.others(attack.number);
            versions.filter_map(|&(number, _)| {
                let animation = list.singles.fullest(number);
                let parts = list.form.moves.as_ref()?.parts(animation)?;
                Some(Wanted {
                    number,
                    animation: u32::try_from(animation).ok()?,
                    swings: (parts.iter().filter(|part| part.is_melee))
                        .map(|part| (part.from, part.until))
                        .collect(),
                    shoots: parts.iter().any(|part| !part.is_melee),
                })
            })
        });
        versions.collect()
    }
}

impl Replay {
    fn wanted(&self) -> Recorded {
        self.tries[self.place]
    }

    fn shown(&self) -> Option<&Arc<Take>> {
        self.read.as_ref()?.1.as_ref().ok()
    }

    /// Both from above during each attack.
    pub(super) fn legs(&self) -> &[Leg] {
        self.shown().map_or(&[], |take| &take.scene.legs)
    }

    pub(super) fn camera(&self) -> Option<Camera> {
        Some(self.shown()?.scene.camera)
    }

    /// When the attack that it is about is at some moment of the replay, in seconds of its
    /// animation.
    pub(super) fn in_attack(&self, time: f32) -> Option<f32> {
        let recap = &self.shown()?.recap;
        Some(time - seconds(recap.from, recap.zero))
    }

    /// Puts everything but the boss on the overlay, and also what it would have done in the
    /// version of the attack with the number `against`. Returns how the boss stands.
    pub(super) fn show(
        &self,
        time: f32,
        against: Option<i32>,
        overlay: &mut Overlay,
    ) -> Option<Pose> {
        let take = self.shown()?;
        let color = |color: u32| {
            let [_, r, g, b] = color.to_be_bytes();
            [r, g, b]
        };
        let colors = Colors {
            player: color(ACCENT.get()),
            hurt: color(BAD.get()),
        };
        let at = take.recap.from + (time * SECOND) as Ticks;
        let pose = take.scene.show(at, &take.recap, &colors, overlay);
        overlay.ghost = None;
        let mut versions = take.scene.versions.iter();
        if let Some(version) = versions.find(|one| Some(one.number) == against) {
            version.show(at, color(INFO.get()), &pose.root, overlay);
        }
        Some(pose)
    }

    /// What there is to say while it can't be shown.
    pub(super) fn problem(&self) -> Option<String> {
        match &self.read {
            Some((which, Err(error))) if *which == self.wanted() => Some(error.clone()),
            Some((_, Ok(_))) => None,
            _ => Some("Loading…".into()),
        }
    }
}

impl FightsState {
    /// The tries of what is chosen in the table that the keyboard goes through, or all of them
    /// if there is nothing to choose from.
    pub(super) fn chosen_tries(&self) -> Tries {
        let Some(attack) = self.single() else {
            return Vec::new();
        };
        let chosen = match self.about {
            replies::About::Hits => self.chosen_way(attack).map(|row| {
                let tries = row.tries.iter();
                tries.map(|place| (During::Try(*place), 0)).collect()
            }),
            replies::About::Punishes => self.chosen_punish(attack).map(|row| {
                let replies = row.replies.iter();
                tries_of(replies.map(|place| &attack.replies[*place]))
            }),
        };
        let all = || (0..attack.tries.len()).map(|place| (During::Try(place), 0));
        chosen.unwrap_or_else(|| all().collect())
    }

    /// Whether some try of the shown attack can be replayed.
    pub(super) fn has_replays(&self) -> bool {
        let is_recorded = |one: &Try| self.recorded.contains(&one.fight);
        let has_any = |attack: &Single| {
            // Those that never got to a hit can have been punished.
            let mut all = attack.tries.iter().chain(&attack.broken);
            all.any(is_recorded)
        };
        self.film.is_shown() && self.single().is_some_and(has_any)
    }

    /// Which fight something was in, and when on its clock.
    pub(super) fn when_in(&self, fight: i64, at: Ticks) -> Option<String> {
        let mut entries = self.book.as_ref()?.entries.iter();
        let entry = entries.find(|entry| entry.id == fight)?;
        let time = clock(entry.played(at));
        Some(format!("Fight {} at {time}", entry.number))
    }

    /// Whether the boss picked an act then.
    fn is_act(&self, moment: Moment) -> bool {
        let entries = self.book.iter().flat_map(|book| &book.entries);
        let entry = entries.into_iter().find(|entry| entry.id == moment.fight);
        let one = entry.and_then(|entry| entry.story.uses.get(moment.place));
        one.is_some_and(|one| one.act().is_some())
    }

    /// A fight of which it is known where everyone was.
    fn recorded(&self, fight: i64) -> Option<&Entry> {
        let mut entries = self.book.as_ref()?.entries.iter();
        entries.find(|entry| entry.id == fight && entry.movement.is_some())
    }

    /// Replays some tries, beginning with one of them or the newest one. Says whether there are
    /// any to replay.
    pub(super) fn replay(&mut self, tries: &Tries, first: Option<During>) -> bool {
        let Some(attack) = self.single() else {
            return false;
        };
        let is_chosen = *tries == self.chosen_tries();
        let tries = tries.iter().rev().filter_map(|&(during, until)| {
            let one = attack.during(during);
            self.recorded(one.fight)?;
            let recorded = Recorded {
                fight: one.fight,
                place: one.place,
                nth: one.nth,
                last: None,
                until,
            };
            Some((during, recorded))
        });
        let (those, tries): (Vec<During>, Vec<Recorded>) = tries.unzip();
        if tries.is_empty() {
            return false;
        }
        let place = first.and_then(|first| those.iter().position(|one| *one == first));
        let before = self.film.replay.take();
        self.film.replay = Some(Replay {
            tries,
            place: place.unwrap_or(0),
            is_chosen,
            read: before.and_then(|before| before.read),
            compared: None,
        });
        true
    }

    pub(super) fn replay_chosen(&mut self) -> bool {
        self.has_replays() && self.replay(&self.chosen_tries(), None)
    }

    /// Goes on with what was chosen now, if something is replayed.
    pub(super) fn replay_on(&mut self) {
        if self.film.replay.is_some() && !self.replay_chosen() {
            self.film.leave_replay();
        }
    }

    /// Goes on with the same tries of an attack in new lists, together with those that are
    /// chosen now.
    pub(super) fn renew_replay(&mut self) {
        // Combos are found again when they are drawn.
        let replay = self.film.replay.as_ref();
        let Some(replay) = replay.filter(|_| self.film.combos.is_none()) else {
            return;
        };
        let still = self.single().map(|attack| {
            let during = |which: &Recorded| {
                let is_it = |one: &Try| {
                    (one.fight, one.place, one.nth) == (which.fight, which.place, which.nth)
                };
                let came = attack.tries.iter().position(is_it).map(During::Try);
                came.or_else(|| attack.broken.iter().position(is_it).map(During::Broken))
            };
            let shown = during(&replay.wanted());
            let chosen = replay.is_chosen.then(|| self.chosen_tries());
            // Another row can be the chosen one now.
            let has_it = |tries: &Tries| {
                shown.is_none_or(|shown| tries.iter().any(|(during, _)| *during == shown))
            };
            let same = || {
                // The newest one is the first of them.
                let tries = replay.tries.iter().rev();
                let tries = tries.filter_map(|which| Some((during(which)?, which.until)));
                tries.collect()
            };
            (chosen.filter(has_it).unwrap_or_else(same), shown)
        });
        if !still.is_some_and(|(tries, shown)| self.replay(&tries, shown)) {
            self.film.leave_replay();
        }
    }
}

impl Film {
    /// Goes to the next one of the tries, or the one before.
    pub(super) fn step_replay(&mut self, by: isize) {
        if let Some(replay) = &mut self.replay {
            let next = replay.place.saturating_add_signed(by);
            replay.place = next.min(replay.tries.len() - 1);
        }
    }
}

impl Desktop {
    /// A number of tries, which replays them when it is clicked. That chooses their row too, if
    /// they have one.
    pub(super) fn replayed(
        &self,
        id: impl Into<ElementId>,
        view: Div,
        tries: Tries,
        choice: Option<Edit>,
        cx: &Context<Self>,
    ) -> Div {
        if tries.is_empty() || !self.fights.has_replays() {
            return view;
        }
        let view = view
            .id(id)
            .cursor_pointer()
            .hover(|s| s.underline())
            .tooltip(|window, cx| Tooltip::new("Replay").build(window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                if let Some(choice) = choice.clone() {
                    this.action(Action::Fights(choice), window, cx);
                }
                let replay = Edit::Film(film::Change::Replay(tries.clone()));
                this.action(Action::Fights(replay), window, cx);
            }));
        div().child(view)
    }

    /// Reads the wanted try unless it is there. Called while the page is drawn.
    pub(super) fn read_replay(&mut self, motion: &Motion, param: u32, cx: &mut Context<Self>) {
        let camera = self.fights.film.camera();
        let Some(replay) = &self.fights.film.replay else {
            return;
        };
        let which = replay.wanted();
        let is_there = (replay.read.as_ref()).is_some_and(|(read, _)| *read == which);
        if is_there || self.fights.film.is_reading {
            return;
        }
        let outcomes = Arc::clone(&self.fights.outcomes);
        let (Some(book), Some(lists)) = (self.fights.book.clone(), self.fights.lists.clone())
        else {
            return;
        };
        let name = book.boss.as_ref().map_or("", |boss| &boss.name).to_owned();
        let bodies = self.fights.film.bodies.take();
        let bodies = bodies
            .filter(|(whose, _)| *whose == name)
            .map(|(_, bodies)| bodies);
        let bodies = bodies.or_else(|| self.boss_bodies(&name));
        let recording = self.fights.recorded(which.fight).and_then(|entry| {
            let fights = store(self.mock.is_some()).ok()??;
            Some((fights, fights.movement_path(entry.id, entry.began_at)))
        });
        let motion = motion.clone();
        let replay = self.fights.film.replay.as_mut().expect("there is one");
        let (Some(mut bodies), Some((fights, file))) = (bodies, recording) else {
            replay.read = Some((which, Err("The recording is gone".into())));
            return;
        };
        self.fights.film.is_reading = true;
        cx.spawn(async move |this, cx| {
            let job = Job {
                which,
                param,
                fights,
                file,
                book,
                lists,
                outcomes,
                motion,
                camera,
            };
            let work = cx.background_executor().spawn(async move {
                let read = job.read(&mut bodies).map(Arc::new);
                (bodies, read.map_err(|error| format!("{error:#}")))
            });
            let (bodies, read) = work.await;
            let _ = this.update(cx, |this, cx| {
                let film = &mut this.fights.film;
                film.bodies = Some((name, bodies));
                film.is_reading = false;
                if let Some(replay) = &mut film.replay {
                    // Another one can be wanted meanwhile.
                    if replay.wanted() == which {
                        let take = read.as_ref().ok().cloned();
                        replay.read = Some((which, read));
                        if let Some(take) = take {
                            let recap = &take.recap;
                            let start = seconds(recap.from, recap.begun);
                            let length = seconds(recap.from, recap.until);
                            film.begin_replay(take.scene.camera, start, length);
                        }
                    }
                }
                cx.notify();
                cx.refresh_windows();
            });
        })
        .detach();
    }

    /// Recorded of the tries is shown, with what goes to another one or back to the attack.
    pub(super) fn replay_steps(
        &self,
        (context, param): (FeatureContext, u32),
        cx: &Context<Self>,
    ) -> Option<Div> {
        let replay = self.fights.film.replay.as_ref()?;
        let (place, count) = (replay.place, replay.tries.len());
        let about = match &replay.read {
            Some((which, Ok(take))) => self.fights.when_in(which.fight, take.recap.begun),
            _ => None,
        };
        let are_combos = self.fights.film.combos.is_some();
        let called = replay.shown().map(|take| {
            let names = self.attack_names(context, param);
            let about = take.recap.attacks.iter().filter(|one| one.is_it);
            let called = about.map(|one| names.called(one.number));
            let called: Vec<_> = called
                .take(if are_combos { usize::MAX } else { 1 })
                .collect();
            called.join(" › ")
        });
        // The wanted one can still be loading.
        let moment = replay.read.as_ref().map(|(which, _)| Moment {
            fight: which.fight,
            place: which.place,
        });
        // Strats are against acts.
        let moment = moment.filter(|moment| self.fights.is_act(*moment));
        let star = called.zip(moment).and_then(|(called, moment)| {
            let at = (Spot::Replay, moment);
            self.star(&self.saved(), at, called, cx)
        });
        let button = |id: &'static str, glyph, name: &'static str, change, enabled| {
            let action = Action::Fights(Edit::Film(change));
            self.icon_button(id, glyph, name, action, enabled, cx)
                .small()
        };
        let newer = icon("chevron").rotate(gpui::radians(std::f32::consts::PI));
        let name = match place {
            0 if are_combos && count > 1 => format!("Most typical, 1 of {count}"),
            _ => format!("Try {} of {count}", place + 1),
        };
        let name = label(name)
            .id("film-try")
            .text_size(dp(13.))
            .whitespace_nowrap()
            .when_some(about, |s, about| {
                s.tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx))
            });
        let several = count > 1;
        let step =
            |id, glyph, name, by, enabled| button(id, glyph, name, film::Change::Step(by), enabled);
        let (before, after) = match are_combos {
            true => ("More typical", "Less typical"),
            false => ("Newer try", "Older try"),
        };
        let alone = (!are_combos).then(|| {
            let tip = "Only the attack · Esc";
            button("film-alone", "close", tip, film::Change::Alone, true)
        });
        Some(
            row()
                .gap_1()
                .children(several.then(|| {
                    let step = step("film-newer", "chevron", before, -1, place > 0);
                    step.icon(newer)
                }))
                .child(name)
                .children(
                    several.then(|| step("film-older", "chevron", after, 1, place + 1 < count)),
                )
                .children(star)
                .children(alone),
        )
    }

    /// What both did in the replayed combo, on a track that is this wide. The boss is above
    /// the player, and below them is the other version of the attack or what the player did in
    /// the try that it is compared with, or how much time a punish left.
    pub(super) fn replay_marks(
        &self,
        (context, param): (FeatureContext, u32),
        width: f32,
    ) -> Vec<AnyElement> {
        let replay = self.fights.film.replay.as_ref();
        let Some((replay, take)) = replay.and_then(|replay| Some((replay, replay.shown()?))) else {
            return Vec::new();
        };
        let recap = &take.recap;
        let names = self.attack_names(context, param);
        let length = seconds(recap.from, recap.until);
        let place = |from: Ticks, until: Ticks| {
            let at = |at: Ticks| (seconds(recap.from, at) / length).clamp(0., 1.);
            (at(from), at(until))
        };
        /// Roughly how wide a letter is, and what is around a name.
        const LETTER: f32 = 6.5;
        const AROUND: f32 = 10.;
        // They are over everything else. Those that don't fit are only in the tooltips.
        let mut titles: Vec<AnyElement> = Vec::new();
        type Text<'a> = (&'a str, String, &'a Shade);
        let mut block = |id: (&'static str, usize), top: f32, text: Text, (from, until)| {
            let (short, name, color) = text;
            let at = place(from, until);
            let needs = short.chars().count() as f32 * LETTER + AROUND;
            if (at.1 - at.0) * width >= needs {
                let title = stretch(at).top(dp(top)).h(dp(20.)).flex().items_center();
                let short = label(short.to_owned()).whitespace_nowrap();
                let short = short.text_size(dp(11.)).text_color(color.rgb());
                titles.push(title.pl(dp(5.)).child(short).into_any_element());
            }
            stretch(at)
                .id(id)
                .top(dp(top))
                .h(dp(20.))
                .rounded(dp(3.))
                // Those right after each other stay apart.
                .border_r_1()
                .border_color(BG.rgb())
                .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
        };
        let mut marks: Vec<AnyElement> = Vec::new();
        for (nth, one) in recap.attacks.iter().enumerate() {
            let (short, name) = (names.name(one.number), names.called(one.number));
            let color = match one.is_it {
                true => rgba((ACCENT.get() << 8) | 0x50),
                false => POPUP_HOVER.rgb(),
            };
            let text = (&*short, name, &TEXT);
            let section = block(("film-attack", nth), 2., text, (one.from, one.until));
            marks.push(section.bg(color).into_any_element());
        }
        let blows = recap.attacks.iter().flat_map(|one| &one.blows);
        for (from, until) in blows {
            let blow = stretch(place(*from, *until)).top(dp(2.)).h(dp(20.));
            marks.push(blow.bg(rgba((BLOW << 8) | 0xb0)).into_any_element());
        }
        let mut did = |id: (&'static str, usize), top: f32, what: What, when, color: &Shade| {
            let mark = match what.doing.is_timed() {
                true => {
                    let text = (what.name(), what.name().to_owned(), &TEXT);
                    block(id, top, text, when).bg(color.alpha(0x30))
                }
                false => stretch(place(when.0, when.1))
                    .id(id)
                    .top(dp(top + 9.))
                    .h(dp(2.))
                    .bg(color.alpha(0x50)),
            };
            marks.push(mark.into_any_element());
        };
        for (nth, one) in recap.moves.iter().enumerate() {
            let when = (one.from, one.until);
            did(("film-move", nth), 26., one.what, when, &TEXT);
        }
        if let Some(version) = self.fights.film.beside() {
            let during = (version.during.start, version.during.end);
            let name = match self.version_phases(param, version.number) {
                Some(phases) => format!("{} · {phases}", names.name(version.number)),
                None => names.name_by_number(version.number),
            };
            let text = (&*name.clone(), name, &TEXT);
            let section = block(("film-version", 0), 50., text, during);
            marks.push(section.bg(INFO.alpha(0x30)).into_any_element());
            for (from, until) in &version.blows {
                let blow = stretch(place(*from, *until)).top(dp(50.)).h(dp(20.));
                marks.push(blow.bg(INFO.alpha(0xb0)).into_any_element());
            }
        } else if let Some(other) = replay.other() {
            let at = |time: f32| recap.zero.saturating_add_signed((time * SECOND) as i64);
            for (nth, (what, from, until)) in other.moves.iter().enumerate() {
                let when = (at(*from), at(*until));
                did(("film-other-move", nth), 50., *what, when, &GOOD);
            }
        }
        if self.fights.film.combos.is_some() {
            for (nth, (from, until)) in recap.spare.iter().enumerate() {
                let left = format!("{:.1} s", seconds(*from, *until));
                let text = (&*left, format!("{left} to spare"), &GOOD);
                let spare = block(("film-spare", nth), 50., text, (*from, *until));
                marks.push(spare.bg(GOOD.alpha(0x30)).into_any_element());
            }
        }
        let hits = recap.hits.iter().enumerate().map(|(nth, hit)| {
            let (at, _) = place(*hit, *hit);
            let time = format!("Hit you at {:.2} s", seconds(recap.from, *hit));
            hit_mark(at)
                // It isn't in the try that is compared.
                .h(dp(46.))
                .id(("film-hit", nth))
                .tooltip(move |window, cx| Tooltip::new(time.clone()).build(window, cx))
                .into_any_element()
        });
        marks.extend(titles);
        marks.extend(hits);
        marks
    }
}

#[cfg(test)]
mod tests {
    use super::{During, FightsState, Recorded, Tries};
    use crate::app::fights::tests::invented;
    use std::collections::HashMap;
    use veyveytool_core::fights::attacks;

    /// All but the last few fights of a boss, in all of which it is known where everyone was.
    fn show(state: &mut FightsState, without: usize) {
        let mut book = invented();
        book.entries.truncate(book.entries.len() - without);
        for entry in &mut book.entries {
            entry.movement = Some(1);
        }
        let scope = state.scope(&book);
        let (lists, _) = attacks::list(&book, &scope, &HashMap::new(), &[]);
        state.take_book(book, Vec::new());
        state.take_lists(lists);
    }

    fn replayed(state: &FightsState) -> Option<(Recorded, usize)> {
        let replay = state.film.replay.as_ref()?;
        Some((replay.wanted(), replay.tries.len()))
    }

    #[test]
    fn a_replay_goes_on_when_another_fight_came() {
        let mut state = FightsState::default();
        show(&mut state, 5);
        // What is chosen has the new tries too.
        let chosen = state.chosen_tries();
        assert!(state.replay(&chosen, None));
        state.film.step_replay(1);
        let (shown, count) = replayed(&state).unwrap();
        show(&mut state, 0);
        let (still, now) = replayed(&state).unwrap();
        assert_eq!(still, shown);
        assert!(now > count);
        // Others stay the same ones.
        let picked: Tries = vec![(During::Try(0), 0), (During::Try(1), 0)];
        assert!(state.replay(&picked, Some(During::Try(0))));
        let before = replayed(&state);
        show(&mut state, 5);
        assert_eq!(replayed(&state), before);
        // One without any of them.
        state.single = Some(1);
        state.lists = Some(Vec::new().into());
        state.renew_replay();
        assert_eq!(replayed(&state), None);
    }
}
