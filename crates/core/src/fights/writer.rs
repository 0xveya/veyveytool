//! Stores a fight while it goes on.
use super::{Part, Saved, Shared};
use anyhow::{Context, Result};
use std::{
    collections::VecDeque,
    fs::File,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant},
};
use veyveytool_fights::{
    movement,
    record::{Header, Mode, Player, Timed},
};
use veyveytool_games::eldenring::fight::Identity;
use veyveytool_storage::Fights;

/// Events are stored this often, and at most this much is lost in a crash.
const EVERY: Duration = Duration::from_secs(1);
/// Frames in a chunk of the movement file, about two seconds.
const CHUNK: usize = 120;
/// Frames that may wait for a slow disk, about 20 seconds.
const MOST_WAITING: usize = 1200;
/// With less than this left on the disk, positions aren't stored any more.
/// Everything else needs far less room.
const ENOUGH: u64 = 500 << 20;
/// How often the end of a fight is tried to be stored, [`EVERY`] so often.
const TRIES: usize = 5;

pub(super) enum Message {
    Began {
        /// Unix time in milliseconds.
        at: i64,
        game_version: String,
        player: Option<Player>,
        /// It was going on already when recording started.
        joined_late: bool,
    },
    /// Who the fight is against. Comes once in a fight, or never.
    Boss(Identity),
    Events(Vec<Timed>),
    Frame(movement::Frame),
    Ended,
}

/// How many frames wait to be written.
#[derive(Clone, Default)]
pub(super) struct Backlog(Arc<AtomicUsize>);

impl Backlog {
    /// Whether there is room for one more.
    pub fn add(&self) -> bool {
        self.0
            .try_update(Ordering::AcqRel, Ordering::Acquire, |waiting| {
                (waiting < MOST_WAITING).then_some(waiting + 1)
            })
            .is_ok()
    }
    fn done(&self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// The fight that is going on.
struct Current {
    header: Header,
    /// How often the mode had been chosen when the fight began.
    mode_choices: u32,
    /// Its ID and number, set once the boss is known. Until then nothing is
    /// stored.
    id: Option<(i64, i64)>,
    /// What isn't stored yet, and how many events are.
    events: Vec<Timed>,
    stored: usize,
    /// The last ones before it had an ID.
    frames: VecDeque<movement::Frame>,
    movement: Option<movement::Writer<File>>,
}

pub(super) struct Writer<'a> {
    fights: &'a Fights,
    shared: Shared,
    backlog: Backlog,
    current: Option<Current>,
    /// The ID of `current` in the shared status.
    shown: Option<i64>,
    last: Instant,
}

impl<'a> Writer<'a> {
    pub fn new(fights: &'a Fights, shared: Shared, backlog: Backlog) -> Self {
        Self {
            fights,
            shared,
            backlog,
            current: None,
            shown: None,
            last: Instant::now(),
        }
    }

    /// Works until the sender is gone.
    pub fn run(mut self, messages: &Receiver<Message>) {
        loop {
            match messages.recv_timeout(EVERY) {
                Ok(message) => self.take(message),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    // Without its end, a fight was cut short.
                    self.store();
                    return self.hide();
                }
            }
            if self.last.elapsed() >= EVERY {
                self.last = Instant::now();
                self.store();
            }
        }
    }

    fn take(&mut self, message: Message) {
        match message {
            Message::Began {
                at,
                game_version,
                player,
                joined_late,
            } => {
                let status = self.shared.get();
                self.current = Some(Current {
                    mode_choices: status.mode_choices,
                    header: Header {
                        game: crate::route::game_id(veyveytool_games::Game::EldenRing).into(),
                        boss: String::new(),
                        boss_name: String::new(),
                        category: status.category,
                        // Without its start it can't show that an attempt went
                        // well. Whoever plays can still count it as one.
                        mode: if joined_late {
                            Mode::Practice
                        } else {
                            status.mode
                        },
                        began_at: at,
                        game_version,
                        player,
                    },
                    id: None,
                    events: Vec::new(),
                    stored: 0,
                    frames: VecDeque::new(),
                    movement: None,
                });
            }
            Message::Boss(boss) => {
                if let Some(current) = &mut self.current {
                    current.header.boss = boss.key;
                    current.header.boss_name = boss.name;
                }
                self.store();
            }
            Message::Events(events) => {
                if let Some(current) = &mut self.current {
                    current.events.extend(events);
                }
            }
            Message::Frame(frame) => {
                self.backlog.done();
                self.move_to(frame);
            }
            Message::Ended => {
                self.close();
                // Also when it failed: nothing is added to the fight any more.
                self.hide();
            }
        }
    }

    /// Gives the fight its place in the database and its movement file.
    fn begin(&mut self, current: &mut Current) -> Result<()> {
        let (id, number) = self
            .fights
            .begin(&current.header)
            .context("The fight can't be saved")?;
        current.id = Some((id, number));
        self.shown = Some(id);
        self.shared.get().current = Some(id);
        let moving = self.begin_movement(current, id);
        self.shared.report(Part::Positions, moving);
        Ok(())
    }

    fn begin_movement(&self, current: &mut Current, id: i64) -> Result<()> {
        let waiting = std::mem::take(&mut current.frames);
        if self.fights.free_space().is_ok_and(|free| free < ENOUGH) {
            anyhow::bail!("The disk is almost full, so positions aren't saved");
        }
        let path = self.fights.movement_path(id, current.header.began_at);
        let file = File::create_new(&path)
            .with_context(|| format!("Positions can't be saved to {}", path.display()))?;
        let mut writer = movement::Writer::new(file, CHUNK)?;
        for frame in waiting {
            writer.push(frame)?;
        }
        current.movement = Some(writer);
        Ok(())
    }

    fn move_to(&mut self, frame: movement::Frame) {
        let Some(current) = &mut self.current else {
            return;
        };
        if current.id.is_none() {
            // Whoever watches a long cutscene first doesn't need all of it.
            if current.frames.len() == MOST_WAITING {
                current.frames.pop_front();
            }
            current.frames.push_back(frame);
            return;
        }
        let Some(writer) = &mut current.movement else {
            return;
        };
        // Looked at about once per chunk.
        let full = frame.at % (2 * 10_000_000) < 200_000
            && self.fights.free_space().is_ok_and(|free| free < ENOUGH);
        let written = if full {
            let flushed = writer.flush().context("Positions can't be saved");
            flushed
                .and_then(|()| anyhow::bail!("The disk is almost full, so positions aren't saved"))
        } else {
            writer.push(frame).context("Positions can't be saved")
        };
        if written.is_err() {
            current.movement = None;
            self.shared.report(Part::Positions, written);
        }
    }

    /// Stores the events that wait, once it is known whom the fight is against. They
    /// stay when that fails, for the next time. Says whether nothing is left.
    fn store(&mut self) -> bool {
        let Some(mut current) = self.current.take() else {
            return true;
        };
        if current.header.boss.is_empty() || current.id.is_some() && current.events.is_empty() {
            self.current = Some(current);
            return true;
        }
        let stored = match current.id {
            Some(_) => Ok(()),
            None => self.begin(&mut current),
        };
        let stored = stored.and_then(|()| self.add(&mut current));
        let is_stored = stored.is_ok();
        // Someone can delete it in another window, and then that is what they wanted.
        let is_gone = |(id, _)| self.fights.has(id).is_ok_and(|there| !there);
        if !is_stored && current.id.is_some_and(is_gone) {
            self.shared.report(Part::Fight, Ok(()));
        } else {
            self.shared.report(Part::Fight, stored);
            self.current = Some(current);
        }
        is_stored
    }

    fn add(&self, current: &mut Current) -> Result<()> {
        let Some((id, _)) = current.id else {
            return Ok(());
        };
        let events = Arc::new(std::mem::take(&mut current.events));
        let added = self.fights.add(id, current.stored, Arc::clone(&events));
        match added {
            Ok(()) => current.stored += events.len(),
            Err(_) => current.events = Arc::unwrap_or_clone(events),
        }
        added.context("The fight can't be saved")
    }

    /// Takes the fight out of the status.
    fn hide(&mut self) {
        let Some(shown) = self.shown.take() else {
            return;
        };
        let mut status = self.shared.get();
        // Another writer can have begun the next fight already.
        if status.current == Some(shown) {
            status.current = None;
        }
        status.changes += 1;
    }

    fn close(&mut self) {
        let mut tries = 1..TRIES;
        let mut stored = self.store();
        while !stored && tries.next().is_some() {
            std::thread::sleep(EVERY);
            stored = self.store();
        }
        let Some(mut current) = self.current.take() else {
            return;
        };
        if let Some(mut writer) = current.movement.take()
            && let Err(error) = writer.flush()
        {
            let error = error.context("Positions can't be saved");
            self.shared.report(Part::Positions, Err(error));
        }
        // A fight that never showed whom it was against isn't one.
        let (Some((id, number)), true) = (current.id, stored) else {
            return;
        };
        // The mode can have been chosen during the fight.
        let status = self.shared.get();
        let mode = match status.mode_choices == current.mode_choices {
            true => current.header.mode,
            false => status.mode,
        };
        drop(status);
        let finish = || {
            let changed = match mode == current.header.mode {
                true => Ok(()),
                false => self.fights.set_mode(id, mode),
            };
            self.fights.finish(id).and(changed)
        };
        let mut finished = finish();
        while finished.is_err() && tries.next().is_some() {
            std::thread::sleep(EVERY);
            finished = finish();
        }
        let is_finished = finished.is_ok();
        self.shared
            .report(Part::Fight, finished.context("The fight can't be saved"));
        if !is_finished {
            return;
        }
        let mut status = self.shared.get();
        status.saved = Some(Saved {
            id,
            number,
            mode,
            boss: current.header.boss,
            boss_name: current.header.boss_name,
            at: Instant::now(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use veyveytool_fights::{
        attempt::{Mark, Noted},
        movement::Frame,
        record::Mode,
    };

    fn began() -> Message {
        Message::Began {
            at: 1_000,
            game_version: "2.7.2".into(),
            player: None,
            joined_late: false,
        }
    }

    fn margit() -> Message {
        Message::Boss(Identity {
            key: "10000850".into(),
            name: "Margit, the Fell Omen".into(),
            defeat_flag: Some(10000850),
        })
    }

    fn mark(at: u64, mark: Mark) -> Message {
        Message::Events(vec![Noted { at, mark }.into()])
    }

    fn frame(backlog: &Backlog, at: u64) -> Message {
        assert!(backlog.add());
        Message::Frame(Frame {
            at,
            ..Frame::default()
        })
    }

    /// Writes all of `messages` to a new folder.
    fn write(
        folder: &tempfile::TempDir,
        shared: &Shared,
        messages: impl FnOnce(&mut dyn FnMut(Message), &Backlog),
    ) -> Fights {
        let fights = Fights::open(folder.path()).unwrap();
        let backlog = Backlog::default();
        let (sender, receiver) = mpsc::channel();
        messages(&mut |message| sender.send(message).unwrap(), &backlog);
        drop(sender);
        Writer::new(&fights, shared.clone(), backlog).run(&receiver);
        fights
    }

    #[test]
    fn a_fight_keeps_what_came_before_its_boss_was_known() {
        let folder = tempfile::tempdir().unwrap();
        let shared = Shared::default();
        let fights = write(&folder, &shared, |send, backlog| {
            send(began());
            send(mark(0, Mark::Began));
            send(frame(backlog, 0));
            send(margit());
            send(frame(backlog, 200_000));
            send(mark(300_000, Mark::Ended));
            send(Message::Ended);
            // Left before a health bar appeared, so nobody knows against whom.
            send(began());
            send(mark(0, Mark::Began));
            send(frame(backlog, 0));
            send(Message::Ended);
        });
        let attempts = fights.attempts("elden-ring", "10000850").unwrap();
        assert_eq!(fights.bosses("elden-ring").unwrap().len(), 1);
        let [attempt] = &attempts[..] else {
            panic!("{attempts:?}")
        };
        assert!(attempt.complete);
        let marks: Vec<_> = attempt.marks.iter().map(|noted| noted.mark).collect();
        assert_eq!(marks, [Mark::Began, Mark::Ended]);
        let file = std::fs::read(fights.movement_path(attempt.id, 1_000)).unwrap();
        let frames = movement::read(&file[..]).unwrap();
        assert_eq!(
            frames
                .frames
                .iter()
                .map(|frame| frame.at)
                .collect::<Vec<_>>(),
            [0, 200_000]
        );
        let status = shared.get();
        assert_eq!(status.problem(), None);
        assert_eq!(status.saved.as_ref().unwrap().id, attempt.id);
    }

    #[test]
    fn a_fight_is_kept_when_its_positions_cannot_be() {
        let folder = tempfile::tempdir().unwrap();
        let shared = Shared::default();
        // Something else is where the first fight's positions go.
        let first = Fights::open(folder.path()).unwrap().movement_path(1, 1_000);
        std::fs::write(first, "").unwrap();
        let fights = write(&folder, &shared, |send, backlog| {
            send(began());
            send(margit());
            send(frame(backlog, 0));
            send(mark(0, Mark::Began));
            send(Message::Ended);
        });
        let attempts = fights.attempts("elden-ring", "10000850").unwrap();
        assert_eq!(attempts[0].marks.len(), 1);
        assert!(shared.get().problems.contains_key(&Part::Positions));
        // Trying again changes nothing for that fight as long as it goes on.
        shared.get().current = Some(attempts[0].id);
        shared.get().forget_problems();
        assert!(shared.get().problem().is_some());
        // Those of the next one can be stored.
        write(&folder, &shared, |send, _| {
            send(began());
            send(margit());
            send(Message::Ended);
        });
        assert_eq!(shared.get().problem(), None);
    }

    #[test]
    fn a_long_intro_leaves_the_positions_right_before_the_boss() {
        let folder = tempfile::tempdir().unwrap();
        let shared = Shared::default();
        let fights = Fights::open(folder.path()).unwrap();
        let backlog = Backlog::default();
        let mut writer = Writer::new(&fights, shared.clone(), backlog.clone());
        writer.take(began());
        let last = MOST_WAITING as u64 + 10;
        for at in 0..=last {
            writer.take(frame(&backlog, at));
        }
        writer.take(margit());
        let id = shared.get().current.unwrap();
        writer.take(Message::Ended);
        let file = std::fs::read(fights.movement_path(id, 1_000)).unwrap();
        let frames = movement::read(&file[..]).unwrap().frames;
        assert_eq!(frames.len(), MOST_WAITING);
        assert_eq!(frames.last().unwrap().at, last);
    }

    #[test]
    fn a_fight_that_is_deleted_meanwhile_is_given_up() {
        let folder = tempfile::tempdir().unwrap();
        let shared = Shared::default();
        let fights = Fights::open(folder.path()).unwrap();
        let mut writer = Writer::new(&fights, shared.clone(), Backlog::default());
        writer.take(began());
        writer.take(margit());
        let id = shared.get().current.unwrap();
        fights.delete(&[id]).unwrap();
        writer.take(mark(0, Mark::Began));
        assert!(!writer.store());
        assert!(writer.current.is_none());
        assert_eq!(shared.get().problem(), None);
        writer.take(Message::Ended);
        assert_eq!(shared.get().saved, None);
    }

    /// Someone chooses a mode.
    fn choose(shared: &Shared, mode: Mode) {
        let mut status = shared.get();
        status.mode = mode;
        status.mode_choices += 1;
    }

    #[test]
    fn a_mode_chosen_during_a_fight_counts_for_it() {
        let folder = tempfile::tempdir().unwrap();
        let shared = Shared::default();
        let fights = Fights::open(folder.path()).unwrap();
        let mut writer = Writer::new(&fights, shared.clone(), Backlog::default());
        writer.take(began());
        writer.take(margit());
        choose(&shared, Mode::Practice);
        writer.take(Message::Ended);
        let attempts = fights.attempts("elden-ring", "10000850").unwrap();
        assert_eq!(attempts[0].header.mode, Mode::Practice);
    }

    #[test]
    fn a_fight_joined_late_is_practice_unless_someone_says_otherwise() {
        let folder = tempfile::tempdir().unwrap();
        let shared = Shared::default();
        let fights = Fights::open(folder.path()).unwrap();
        let mut writer = Writer::new(&fights, shared.clone(), Backlog::default());
        let late = || Message::Began {
            at: 1_000,
            game_version: "2.7.2".into(),
            player: None,
            joined_late: true,
        };
        writer.take(late());
        writer.take(margit());
        assert!(shared.get().current.is_some());
        writer.take(Message::Ended);
        assert_eq!(shared.get().current, None);
        writer.take(late());
        writer.take(margit());
        // That is what new fights are anyway, but this one wasn't.
        choose(&shared, Mode::Practice);
        choose(&shared, Mode::Attempt);
        writer.take(Message::Ended);
        let attempts = fights.attempts("elden-ring", "10000850").unwrap();
        let modes: Vec<_> = attempts.iter().map(|one| one.header.mode).collect();
        assert_eq!(modes, [Mode::Practice, Mode::Attempt]);
    }
}
