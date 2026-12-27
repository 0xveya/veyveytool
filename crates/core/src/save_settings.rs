//! Settings that come with a save, like No Death: turned on or off once its
//! character is in the game, and put back when a save without them is loaded.
use crate::{catalog, domain::Section};
use anyhow::Result;
use std::time::{Duration, Instant};
use veyveytool_games::{Command, Game};
pub use veyveytool_saves::meta::Setting;

/// How long a setting may take to be there or to stay as it was set, before
/// that's given up on.
const PATIENCE: Duration = Duration::from_secs(5);

/// How often to try to put something back before the game is let go of.
const LAST_TRIES: u32 = 10;
const LAST_WAIT: Duration = Duration::from_millis(20);

/// Settings a save can't bring along: they change the character instead of how
/// the game behaves, or have to follow the loading screen by themselves.
const NOT_OFFERED: [&str; 2] = ["no-clip", "rune-arc"];

/// What a save of this game can turn on and off, with where that is.
pub fn offered(game: Game) -> impl Iterator<Item = (Section, &'static str, &'static Command)> {
    [Section::Player, Section::Utility]
        .into_iter()
        .flat_map(move |section| {
            (catalog::controls(game, section).iter())
                .filter(|command| matches!(command, Command::Toggle(_)))
                .filter_map(move |command| Some((section, command.key()?, command)))
        })
        .filter(move |(_, key, _)| {
            match (*key, game) {
                // Only Dark Souls turns it off for every loading screen.
                ("all-no-damage", game) => game != Game::DarkSouls1,
                // It's only taken out of the game at the next loading screen,
                // which may be after the app has let go of the game.
                ("fast-quitout", game) => game != Game::DarkSouls2,
                (key, _) => !NOT_OFFERED.contains(&key),
            }
        })
}

/// What a setting is called, or its command if this version doesn't know it.
pub fn name(game: Game, command: &str) -> String {
    [Section::Player, Section::Utility]
        .into_iter()
        .flat_map(|section| catalog::controls(game, section))
        .find(|control| control.key() == Some(command))
        .map_or_else(|| command.to_owned(), ToString::to_string)
}

/// The settings in a game, or what stands for them.
pub trait Switches {
    /// `None` while that can't be told.
    fn is_on(&self, command: &str) -> Option<bool>;
    fn set(&mut self, command: &str, on: bool) -> Result<()>;
}

/// Those of the attached game.
pub struct InGame(pub Game);

impl InGame {
    fn find(&self, command: &str) -> Option<&'static Command> {
        offered(self.0)
            .find(|(_, key, _)| *key == command)
            .map(|(.., command)| command)
    }
}

impl Switches for InGame {
    fn is_on(&self, command: &str) -> Option<bool> {
        match self.find(command)? {
            Command::Toggle(toggle) => toggle.is().ok(),
            _ => None,
        }
    }

    fn set(&mut self, command: &str, on: bool) -> Result<()> {
        match self.find(command) {
            Some(Command::Toggle(toggle)) => toggle.set(on),
            _ => Ok(()),
        }
    }
}

/// Whether the character is in the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Character {
    /// In the menu, or behind a loading screen.
    Away,
    /// There, but not to be touched yet.
    Arriving,
    Ready,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Held {
    command: String,
    on: bool,
    /// What it was before a save changed it.
    before: bool,
    /// It isn't as it should be since then.
    lost: Option<Instant>,
}

/// A setting to put back as it was before a save changed it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Owed {
    held: Held,
    since: Instant,
    /// It was set, but maybe not taken.
    is_set: bool,
    /// The user knows that it doesn't work.
    is_told: bool,
}

impl Owed {
    fn new(held: Held, since: Instant) -> Self {
        Self {
            held,
            since,
            is_set: false,
            is_told: false,
        }
    }

    /// Whether that's settled: it's back, or someone else changed it since.
    fn put_back(&mut self, switches: &mut impl Switches, changes: &mut Changes) -> bool {
        let Held {
            command,
            on,
            before,
            ..
        } = &self.held;
        if before == on {
            return true;
        }
        if switches.is_on(command) == Some(*on) && switches.set(command, *before).is_ok() {
            self.is_set = true;
        }
        match switches.is_on(command) {
            Some(now) if now != *on => {
                if self.is_set {
                    changes.put_back.push((command.clone(), *before));
                }
                true
            }
            _ => false,
        }
    }
}

/// What became of the settings, to tell the user.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Now as the save wants them.
    pub set: Vec<(String, bool)>,
    /// Now as they were before a save changed them.
    pub put_back: Vec<(String, bool)>,
    pub failed: Vec<String>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn describe(&self, game: Game) -> String {
        let list = |of: &[(String, bool)]| {
            let each = of.iter().map(|(command, on)| {
                format!("{} {}", name(game, command), if *on { "on" } else { "off" })
            });
            each.collect::<Vec<_>>().join(", ")
        };
        let failed: Vec<_> = (self.failed.iter())
            .map(|command| name(game, command))
            .collect();
        let parts = [
            (!self.set.is_empty()).then(|| format!("For this save: {}", list(&self.set))),
            (!self.put_back.is_empty()).then(|| format!("Back to {}", list(&self.put_back))),
            (!failed.is_empty()).then(|| format!("Couldn't change {}", failed.join(", "))),
        ];
        parts.into_iter().flatten().collect::<Vec<_>>().join(". ")
    }
}

/// Keeps the game's settings as the loaded save wants them.
#[derive(Default)]
pub struct Keeper {
    /// What the save that was loaded last wants, per game.
    wanted: Vec<(Game, Vec<(String, bool)>)>,
    held: Vec<Held>,
    /// Tried until it works.
    owed: Vec<Owed>,
    /// The save hasn't been in the game yet.
    is_new: bool,
    /// The character is still the one from before the save was loaded.
    is_old: bool,
    /// What's wanted was compared with this character since then.
    since: Option<Instant>,
    /// Wanted, but not told apart from off yet.
    unread: Vec<(String, bool)>,
}

impl Keeper {
    /// A save was loaded that comes with these. `is_playing` tells that a
    /// character is in the attached game, which then isn't the save's yet.
    pub fn want(&mut self, game: Game, settings: &[Setting], is_playing: bool) {
        self.wanted.retain(|(other, _)| *other != game);
        let known = settings.iter().filter_map(|setting| {
            let is_known = offered(game).any(|(_, key, _)| key == setting.command);
            let on = setting.on()?;
            is_known.then(|| (setting.command.clone(), on))
        });
        self.wanted.push((game, known.collect()));
        self.is_old = is_playing;
        self.is_new = true;
        self.since = None;
        self.unread.clear();
    }

    /// The user changed it, so from now on it's theirs.
    pub fn by_hand(&mut self, game: Game, command: &str) {
        self.held.retain(|held| held.command != command);
        self.owed.retain(|owed| owed.held.command != command);
        self.unread.retain(|(other, _)| other != command);
        // Those of a save that isn't in the game yet still count.
        if !self.is_new {
            for (_, wanted) in self.wanted.iter_mut().filter(|(other, _)| *other == game) {
                wanted.retain(|(other, _)| other != command);
            }
        }
    }

    /// Commands that are as a save wants them.
    pub fn held(&self) -> impl Iterator<Item = (&str, bool)> {
        (self.held.iter()).map(|held| (held.command.as_str(), held.on))
    }

    /// Look at the game again. Tells what changed, once.
    pub fn poll(
        &mut self,
        game: Game,
        character: Character,
        now: Instant,
        switches: &mut impl Switches,
    ) -> Changes {
        let mut changes = Changes::default();
        match character {
            Character::Away => {
                self.is_old = false;
                self.since = None;
                return changes;
            }
            Character::Arriving => return changes,
            Character::Ready if self.is_old => return changes,
            Character::Ready => {}
        }
        if self.since.is_none() {
            let wanted = (self.wanted.iter()).find(|(other, _)| *other == game);
            self.unread = wanted.map(|(_, wanted)| wanted.clone()).unwrap_or_default();
            self.since = Some(now);
            self.is_new = false;
            let unread = &self.unread;
            let gone =
                (self.held).extract_if(.., |held| !unread.iter().any(|(c, _)| *c == held.command));
            self.owed.extend(gone.map(|held| Owed::new(held, now)));
        }
        self.take(now, switches, &mut changes);
        self.repay(now, switches, &mut changes);
        self.keep(now, switches, &mut changes);
        changes
    }

    /// Start with what can be told by now.
    fn take(&mut self, now: Instant, switches: &mut impl Switches, changes: &mut Changes) {
        let is_late = (self.since).is_some_and(|since| now.duration_since(since) > PATIENCE);
        for (command, on) in std::mem::take(&mut self.unread) {
            let known = self.held.iter_mut().find(|held| held.command == command);
            if let Some(held) = known {
                if held.on != on {
                    held.on = on;
                    changes.set.push((command, on));
                }
                continue;
            }
            let owed = self
                .owed
                .iter()
                .position(|owed| owed.held.command == command);
            if let Some(owed) = owed {
                // As it was before the first save that changed it.
                let held = self.owed.swap_remove(owed).held;
                changes.set.push((command, on));
                self.held.push(Held {
                    on,
                    lost: None,
                    ..held
                });
                continue;
            }
            match switches.is_on(&command) {
                Some(before) => {
                    changes.set.push((command.clone(), on));
                    self.held.push(Held {
                        command,
                        on,
                        before,
                        lost: None,
                    });
                }
                None if is_late => changes.failed.push(command),
                None => self.unread.push((command, on)),
            }
        }
    }

    /// Put back what the last save changed. It's said once if that doesn't
    /// work, and still tried.
    fn repay(&mut self, now: Instant, switches: &mut impl Switches, changes: &mut Changes) {
        self.owed.retain_mut(|owed| {
            if owed.put_back(switches, changes) {
                return false;
            }
            if !owed.is_told && now.duration_since(owed.since) > PATIENCE {
                owed.is_told = true;
                changes.failed.push(owed.held.command.clone());
            }
            true
        });
    }

    /// Set again what the game changed, as it does for a new character.
    fn keep(&mut self, now: Instant, switches: &mut impl Switches, changes: &mut Changes) {
        self.held.retain_mut(|held| {
            if switches.is_on(&held.command) != Some(!held.on) {
                held.lost = None;
                return true;
            }
            let lost = *held.lost.get_or_insert(now);
            if now.duration_since(lost) <= PATIENCE {
                // Tried again with the next look.
                let _ = switches.set(&held.command, held.on);
                return true;
            }
            changes.set.retain(|(command, _)| *command != held.command);
            changes.failed.push(held.command.clone());
            false
        });
    }

    /// Put everything back before the game is let go of. The save still wants
    /// its settings if the game is attached again. Without a character there
    /// may be nothing left that could be put back.
    pub fn let_go(&mut self, is_playing: bool, switches: &mut impl Switches) -> Changes {
        let mut changes = Changes::default();
        let now = Instant::now();
        let mut owed = std::mem::take(&mut self.owed);
        owed.extend(self.held.drain(..).map(|held| Owed::new(held, now)));
        for tries in 1..=LAST_TRIES {
            owed.retain_mut(|owed| !owed.put_back(switches, &mut changes));
            if !is_playing {
                owed.retain(|owed| switches.is_on(&owed.held.command).is_some());
            }
            if owed.is_empty() {
                break;
            }
            if tries < LAST_TRIES {
                std::thread::sleep(LAST_WAIT);
            }
        }
        (changes.failed).extend(owed.into_iter().map(|owed| owed.held.command));
        self.forget();
        changes
    }

    /// The game is gone, and its settings with it.
    pub fn forget(&mut self) {
        self.held.clear();
        self.owed.clear();
        self.unread.clear();
        self.is_old = false;
        self.since = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const GAME: Game = Game::DarkSouls3;
    const DEATH: &str = "no-death";
    const STAMINA: &str = "infinite-stamina";

    #[derive(Default)]
    struct Fake {
        on: BTreeMap<String, bool>,
        is_stuck: bool,
    }
    impl Switches for Fake {
        fn is_on(&self, command: &str) -> Option<bool> {
            self.on.get(command).copied()
        }
        fn set(&mut self, command: &str, on: bool) -> Result<()> {
            if !self.is_stuck {
                self.on.insert(command.into(), on);
            }
            Ok(())
        }
    }

    struct Session {
        keeper: Keeper,
        game: Fake,
        now: Instant,
    }

    impl Session {
        fn new(on: &[(&str, bool)]) -> Self {
            let on = on.iter().map(|(command, on)| ((*command).into(), *on));
            Self {
                keeper: Keeper::default(),
                game: Fake {
                    on: on.collect(),
                    is_stuck: false,
                },
                now: Instant::now(),
            }
        }

        fn poll(&mut self, character: Character) -> Changes {
            self.now += Duration::from_millis(100);
            (self.keeper).poll(GAME, character, self.now, &mut self.game)
        }

        /// Load a save while playing, and then its character.
        fn load(&mut self, settings: &[(&str, bool)]) -> Changes {
            let settings: Vec<_> = (settings.iter())
                .map(|(command, on)| Setting::new(command, *on))
                .collect();
            self.keeper.want(GAME, &settings, true);
            assert!(self.poll(Character::Ready).is_empty(), "it's the old one");
            self.poll(Character::Away);
            self.poll(Character::Ready)
        }

        fn is_on(&self, command: &str) -> bool {
            self.game.on[command]
        }
    }

    fn list(of: &[(&str, bool)]) -> Vec<(String, bool)> {
        of.iter().map(|(name, on)| ((*name).into(), *on)).collect()
    }

    #[test]
    fn every_game_offers_no_death_and_each_setting_once() {
        for game in [
            Game::DarkSouls1,
            Game::DarkSouls2,
            Game::DarkSouls3,
            Game::EldenRing,
            Game::Bloodborne,
        ] {
            let mut keys: Vec<_> = offered(game).map(|(_, key, _)| key).collect();
            assert!(keys.contains(&DEATH), "{game}");
            let count = keys.len();
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), count, "{game}");
            assert!(!keys.contains(&"rune-arc") && !keys.contains(&"no-clip"));
        }
        // Dark Souls II needs a loading screen to put it back.
        let has = |game| offered(game).any(|(_, key, _)| key == "fast-quitout");
        assert!(has(Game::DarkSouls1) && !has(Game::DarkSouls2));
        assert_eq!(name(Game::DarkSouls2, "fast-quitout"), "Fast Quitout");
        assert_eq!(name(GAME, DEATH), "No Death");
        assert_eq!(name(GAME, "from-later"), "from-later");
    }

    #[test]
    fn a_save_brings_its_settings_and_the_next_puts_them_back() {
        let mut session = Session::new(&[(DEATH, false), (STAMINA, true)]);
        let changes = session.load(&[(DEATH, true), (STAMINA, true)]);
        assert_eq!(changes.set, list(&[(DEATH, true), (STAMINA, true)]));
        assert_eq!(
            changes.describe(GAME),
            "For this save: No Death on, Infinite Stamina on"
        );
        assert!(session.is_on(DEATH));
        assert!(session.poll(Character::Ready).is_empty(), "it's told once");

        let changes = session.load(&[]);
        // Stamina was on before, so nothing changes about it.
        assert_eq!(changes.put_back, list(&[(DEATH, false)]));
        assert_eq!(changes.describe(GAME), "Back to No Death off");
        assert!(!session.is_on(DEATH) && session.is_on(STAMINA));
        assert!(session.load(&[]).is_empty());
    }

    #[test]
    fn a_chain_of_saves_ends_where_it_started() {
        let mut session = Session::new(&[(DEATH, false)]);
        session.load(&[(DEATH, true)]);
        let changes = session.load(&[(DEATH, false)]);
        assert_eq!(changes.set, list(&[(DEATH, false)]));
        assert!(!session.is_on(DEATH));
        session.load(&[(DEATH, true)]);
        assert!(session.is_on(DEATH));
        session.load(&[]);
        assert!(!session.is_on(DEATH));
    }

    #[test]
    fn dying_or_loading_again_keeps_them_quietly() {
        let mut session = Session::new(&[(DEATH, false)]);
        session.load(&[(DEATH, true)]);
        session.poll(Character::Away);
        // As the game does for a new character.
        session.game.on.insert(DEATH.into(), false);
        assert!(session.poll(Character::Arriving).is_empty());
        assert!(!session.is_on(DEATH));
        assert!(session.poll(Character::Ready).is_empty());
        assert!(session.is_on(DEATH));
        assert!(session.load(&[(DEATH, true)]).is_empty());
        session.load(&[]);
        assert!(!session.is_on(DEATH));
    }

    #[test]
    fn what_the_user_changes_stays_that_way() {
        let mut session = Session::new(&[(DEATH, false)]);
        session.load(&[(DEATH, true)]);
        session.game.on.insert(DEATH.into(), false);
        session.keeper.by_hand(GAME, DEATH);
        session.poll(Character::Ready);
        session.poll(Character::Away);
        session.poll(Character::Ready);
        assert!(!session.is_on(DEATH));

        // Until the save is loaded again; then it's what's put back.
        session.game.on.insert(DEATH.into(), true);
        session.load(&[(DEATH, false)]);
        assert!(!session.is_on(DEATH));
        session.load(&[]);
        assert!(session.is_on(DEATH));
    }

    #[test]
    fn what_the_user_changes_behind_a_loading_screen_stays_too() {
        let mut session = Session::new(&[(DEATH, false)]);
        session.load(&[(DEATH, true)]);
        session.poll(Character::Away);
        session.game.on.insert(DEATH.into(), false);
        session.keeper.by_hand(GAME, DEATH);
        assert!(session.poll(Character::Ready).is_empty());
        assert!(!session.is_on(DEATH));

        // But a save that was just loaded still brings its own.
        session
            .keeper
            .want(GAME, &[Setting::new(DEATH, true)], true);
        session.poll(Character::Away);
        session.keeper.by_hand(GAME, DEATH);
        session.poll(Character::Ready);
        assert!(session.is_on(DEATH));
    }

    #[test]
    fn what_cant_be_put_back_at_once_is_tried_until_it_works() {
        let mut session = Session::new(&[(DEATH, false)]);
        session.load(&[(DEATH, true)]);
        // It can't be read for a moment.
        session.keeper.want(GAME, &[], true);
        session.poll(Character::Away);
        session.game.on.clear();
        assert!(session.poll(Character::Ready).is_empty());
        session.game.on.insert(DEATH.into(), true);
        let changes = session.poll(Character::Ready);
        assert_eq!(changes.put_back, list(&[(DEATH, false)]));
        assert!(!session.is_on(DEATH));

        // It can't be changed for long.
        session.load(&[(DEATH, true)]);
        session.game.is_stuck = true;
        session.load(&[]);
        let told: Vec<_> = (0..200)
            .flat_map(|_| session.poll(Character::Ready).failed)
            .collect();
        assert_eq!(told, [DEATH]);
        // The next save goes on from how it was at first.
        session.game.is_stuck = false;
        session.load(&[(DEATH, true)]);
        assert!(session.is_on(DEATH));
        assert_eq!(
            session.load(&[]).put_back,
            list(&[(DEATH, false)]),
            "not as the save before had it"
        );
    }

    #[test]
    fn letting_go_tells_what_is_left() {
        for (is_playing, left) in [(true, vec![DEATH, STAMINA]), (false, vec![DEATH])] {
            let mut session = Session::new(&[(DEATH, false), (STAMINA, false)]);
            session.load(&[(DEATH, true), (STAMINA, true)]);
            session.game.is_stuck = true;
            session.game.on.remove(STAMINA);
            let changes = session.keeper.let_go(is_playing, &mut session.game);
            assert_eq!(changes.failed, left);
        }
    }

    #[test]
    fn letting_go_puts_everything_back_and_attaching_brings_it_again() {
        let mut session = Session::new(&[(DEATH, false)]);
        // Loaded before the game was started.
        let wanted = [Setting::new(DEATH, true)];
        session.keeper.want(GAME, &wanted, false);
        assert!(!session.poll(Character::Ready).is_empty());
        assert_eq!(session.keeper.held().collect::<Vec<_>>(), [(DEATH, true)]);
        let changes = session.keeper.let_go(true, &mut session.game);
        assert_eq!(changes.put_back, list(&[(DEATH, false)]));
        assert_eq!(session.keeper.held().count(), 0);
        assert!(!session.is_on(DEATH));
        session.poll(Character::Ready);
        assert!(session.is_on(DEATH));

        // A closed game is started with nothing on.
        session.keeper.forget();
        session.game.on.insert(DEATH.into(), false);
        session.poll(Character::Ready);
        assert!(session.is_on(DEATH));
    }

    #[test]
    fn a_save_of_another_game_changes_nothing_here() {
        let mut session = Session::new(&[(DEATH, false)]);
        let wanted = [Setting::new(DEATH, true)];
        session.keeper.want(Game::EldenRing, &wanted, false);
        assert!(session.poll(Character::Ready).is_empty());
        assert!(!session.is_on(DEATH));
    }

    #[test]
    fn what_cant_be_changed_is_said_once() {
        let mut session = Session::new(&[(DEATH, false)]);
        session.game.is_stuck = true;
        session.load(&[(DEATH, true), (STAMINA, true)]);
        let told: Vec<_> = (0..200)
            .map(|_| session.poll(Character::Ready))
            .filter(|changes| !changes.is_empty())
            .flat_map(|changes| changes.failed)
            .collect();
        assert_eq!(told.len(), 2, "{told:?}");
        assert!(told.contains(&DEATH.to_owned()) && told.contains(&STAMINA.to_owned()));
        session.game.is_stuck = false;
        session.poll(Character::Ready);
        assert!(!session.is_on(DEATH), "it was given up on");
    }

    #[test]
    fn settings_of_a_newer_version_are_left_alone() {
        let mut session = Session::new(&[(DEATH, false), ("game-speed", false)]);
        let mut speed = Setting::new("game-speed", true);
        speed.value = "0.8".into();
        session.keeper.want(GAME, &[speed], false);
        assert!(session.poll(Character::Ready).is_empty());
    }
}
