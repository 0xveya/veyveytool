//! Fake "attached" backend for previewing and testing the attached UI without
//! a running game. Enable with `--mock` or `VEYVEYTOOL_MOCK=1`.
//!
//! Control requests are applied to local state instead of game memory; game
//! switches still go to the real service so search indexes stay correct.

use super::*;
use std::collections::HashMap;
use veyveytool_core::maps::{
    ProgressState, library,
    tracking::{self, LiveSnapshot, Observation, ObservationState, PlayerPosition, StatusBinding},
    warp,
};
use veyveytool_core::{
    game::{Command, ValCmd},
    save_settings::{self, Keeper},
    target::{Choice, Effect, Gauge, ResistanceMeter, Target},
};

fn key(game: Game, section: Section, index: usize) -> (String, usize) {
    (format!("{game:?}/{section:?}"), index)
}

/// What a real game would tell about a save made in it.
pub(super) fn facts(game: Game) -> veyveytool_core::facts::Facts {
    let mut alive = veyveytool_core::facts::boss_names(game);
    let killed = alive.drain(..alive.len().min(2)).collect();
    let mut facts = veyveytool_core::facts::Facts {
        killed: Some(killed),
        ..Default::default()
    };
    let boss = alive.first().cloned();
    let weapon = (game == Game::DarkSouls1).then(|| "Uchigatana +15".to_owned());
    for (key, value) in [
        ("boss", boss),
        ("weapon", weapon),
        ("level", Some("42".into())),
    ] {
        if let Some(value) = value {
            facts.fields.insert(key.into(), value);
        }
    }
    facts.alive = alive;
    facts
}

pub(super) struct Mock {
    attached: bool,
    values: HashMap<(String, usize), String>,
    /// The act a Practice/Repeat request asked for, shown as repeating.
    repeating: Option<u32>,
    /// The phase the target was forced into.
    phase: Option<&'static str>,
    skin: veyveytool_core::ds1_skin::Settings,
    skin_color: Option<veyveytool_core::ds1_skin::Rgb>,
    logging: bool,
    events: std::sync::Arc<Vec<veyveytool_core::events::EventRow>>,
    since: Instant,
    keeper: Keeper,
    /// Since when boss fights are being recorded.
    recording: Option<Instant>,
    fight_mode: veyveytool_fights::record::Mode,
    /// What the page shows, and what the fights are recorded in.
    pub(super) fight_category: i64,
    recording_in: i64,
}

/// A run that killed every third boss and lit every second bonfire.
fn progress(game: Game) -> LiveSnapshot {
    let edition = game.into();
    let destinations: HashMap<String, StatusBinding> = (warp::destinations(edition).into_iter())
        .filter_map(|place| Some((place.id, place.automatic?)))
        .collect();
    let watches = tracking::watches(edition, library::pack(edition).ok());
    let observations = watches
        .into_iter()
        .enumerate()
        .filter_map(|(index, watch)| {
            let state = match destinations.get(&watch.destination_id)? {
                StatusBinding::EventFlag { when_set, .. } if index % 3 == 0 => *when_set,
                StatusBinding::EventFlag { when_clear, .. } => *when_clear,
                StatusBinding::Ds2Bonfire { .. } if index % 2 == 0 => ProgressState::Unlocked,
                StatusBinding::Ds2Bonfire { .. } => ProgressState::Locked,
            };
            Some(Observation {
                place: watch.place,
                destination_id: watch.destination_id,
                state: ObservationState::Known { state },
            })
        });
    LiveSnapshot {
        game: edition,
        pid: 4242,
        observed_at_unix_ms: 0,
        observations: observations.collect(),
    }
}

/// A fight that goes on: the act it does, its animation and how far away you
/// are.
struct Fight {
    act: u32,
    animation: u32,
    distance: f32,
    angle: f32,
    health: f32,
}

impl Fight {
    /// Margit, who does each of some acts for a while and rests between them.
    fn at(seconds: f32, repeating: Option<u32>) -> Self {
        const ACTS: [(u32, u32); 6] = [
            (1, 3000),
            (4, 3014),
            (11, 3019),
            (3, 3011),
            (7, 3029),
            (2, 3006),
        ];
        const EACH: f32 = 4.;
        let turn = (seconds / EACH) as usize;
        let of_turn = ACTS[turn % ACTS.len()];
        let repeated = repeating.map(|act| {
            let known = ACTS.iter().find(|(number, _)| *number == act);
            known.copied().unwrap_or((act, 0))
        });
        let (act, animation) = repeated.unwrap_or(of_turn);
        let rests = seconds % EACH > EACH - 1.;
        Self {
            act,
            animation: if rests { 0 } else { animation },
            distance: 6. + 5. * (seconds / 5.).sin(),
            angle: (seconds * 12.) % 360.,
            health: 1. - (seconds / 90.) % 1.,
        }
    }
}

/// The phases of the enemy that is targeted here, in the one that was forced.
fn phases(game: Game, forced: Option<&str>) -> Vec<Choice> {
    let (names, forms): (&[_], _) = match game {
        // The Soul of Cinder changes between all but the last one.
        Game::DarkSouls3 => (&["Sword", "Lance", "Curved sword", "Staff", "Gwyn"], 4),
        Game::DarkSouls2 | Game::EldenRing => (&["Phase 1", "Phase 2"], 0),
        _ => (&[], 0),
    };
    let now = (names.iter())
        .position(|name| Some(*name) == forced)
        .unwrap_or_default();
    (names.iter().enumerate())
        .map(|(index, name)| Choice {
            name,
            now: index == now,
            can_force: index > now || (index != now && now < forms),
            on_hit: *name == "Gwyn",
            assumed: game == Game::DarkSouls2,
        })
        .collect()
}

/// The made-up values, as settings a save can change.
struct Values<'a>(&'a mut Mock, Game);

impl Values<'_> {
    fn find(&self, command: &str) -> Option<(Section, usize, &'static Command)> {
        let (section, _, command) =
            save_settings::offered(self.1).find(|(_, key, _)| *key == command)?;
        let at = (catalog::controls(self.1, section).iter())
            .position(|other| other.key() == command.key())?;
        Some((section, at, command))
    }
}

impl save_settings::Switches for Values<'_> {
    fn is_on(&self, command: &str) -> Option<bool> {
        let (section, at, command) = self.find(command)?;
        Some(self.0.value(self.1, section, at, command)? == "On")
    }

    fn set(&mut self, command: &str, on: bool) -> anyhow::Result<()> {
        if let Some((section, at, _)) = self.find(command) {
            let value = if on { "On" } else { "Off" };
            (self.0.values).insert(key(self.1, section, at), value.into());
        }
        Ok(())
    }
}

impl Mock {
    /// Load the character of a save that comes with these settings.
    fn load_save(&mut self, game: Game, settings: &[save_settings::Setting]) -> String {
        let mut keeper = std::mem::take(&mut self.keeper);
        keeper.want(game, settings, false);
        let now = std::time::Instant::now();
        let ready = save_settings::Character::Ready;
        let changes = keeper.poll(game, ready, now, &mut Values(self, game));
        self.keeper = keeper;
        changes.describe(game)
    }

    pub(super) fn new() -> Self {
        Self {
            attached: true,
            values: HashMap::new(),
            repeating: None,
            phase: None,
            skin: Default::default(),
            skin_color: None,
            logging: false,
            events: Default::default(),
            since: Instant::now(),
            keeper: Keeper::default(),
            recording: None,
            fight_mode: veyveytool_fights::record::Mode::Attempt,
            fight_category: veyveytool_core::fights::NORMAL,
            recording_in: veyveytool_core::fights::NORMAL,
        }
    }

    fn initial(command: &Command, index: usize) -> Option<String> {
        // Values whose range makes a generic placeholder look broken.
        let plausible = match command.to_string().as_str() {
            "Collision Draw Mode" => Some("1"),
            "Targeting View Distance" => Some("100.0"),
            "FPS Cap" => Some("60.0"),
            "Clear Count" => Some("0"),
            _ => None,
        };
        if let Some(value) = plausible {
            return Some(value.into());
        }
        Some(match command {
            Command::Toggle(_) => if index % 4 == 1 { "On" } else { "Off" }.into(),
            Command::Stat(_) => (12 + (index * 7) % 30).to_string(),
            Command::Value(ValCmd::F32(_)) => "1.0".into(),
            Command::Value(ValCmd::ActArray(_) | ValCmd::Phase(_)) => String::new(),
            Command::Value(_) => (1500 + index * 250).to_string(),
            Command::Option(_) => "Off".into(),
            Command::Unit(_) => return None,
        })
    }

    fn value(
        &self,
        game: Game,
        section: Section,
        index: usize,
        command: &Command,
    ) -> Option<String> {
        self.values
            .get(&key(game, section, index))
            .cloned()
            .or_else(|| Self::initial(command, index))
    }

    /// Recording as it would go: some seconds of waiting, then a fight that is
    /// over after half a minute.
    pub(super) fn fights(&self) -> veyveytool_core::fights::Status {
        use std::time::Duration;
        use veyveytool_core::fights::{Saved, State, Status};
        const WAIT: Duration = Duration::from_secs(5);
        const FIGHT: Duration = Duration::from_secs(30);
        let mut status = Status {
            mode: self.fight_mode,
            category: self.recording_in,
            ..Status::default()
        };
        let Some(on) = self.recording else {
            return status;
        };
        let name = "Morgott, the Omen King".to_owned();
        let (begins, ends) = (on + WAIT, on + WAIT + FIGHT);
        let now = std::time::Instant::now();
        status.state = if now >= begins && now < ends {
            State::Recording {
                boss: Some(name.clone()),
                since: begins,
            }
        } else {
            State::Waiting
        };
        status.saved = (now >= ends).then(|| Saved {
            id: 0,
            number: 80,
            mode: self.fight_mode,
            boss: "11000800".into(),
            boss_name: name,
            at: ends,
        });
        status
    }

    /// Overlay the fake attachment on top of the real service snapshot.
    pub(super) fn apply(&self, snapshot: &mut Snapshot, game: Game) {
        if !self.attached {
            snapshot.connection = None;
            snapshot.game = None;
            return;
        }
        snapshot.connection = Some(format!("{game} · mock"));
        snapshot.game = Some(game);
        snapshot.pid = Some(4242);
        snapshot.player_loaded = true;
        if snapshot.hits.counting != veyveytool_core::hits::Counting::On {
            snapshot.hits = std::sync::Arc::new(veyveytool_core::hits::Feed {
                counting: veyveytool_core::hits::Counting::On,
                ..Default::default()
            });
        }
        snapshot.ds1_ready = true;
        let effects: &[(u32, Option<f32>)] = match game {
            Game::EldenRing => &[(3450, None), (110, Some(12.4)), (1680, Some(41.))],
            Game::DarkSouls3 => &[(3290, None), (130, Some(25.))],
            Game::DarkSouls1 => &[(2200, None), (6300, None), (40, Some(1.))],
            _ => &[],
        };
        snapshot.player_effects = (effects.iter())
            .map(|&(id, time_left)| Effect { id, time_left })
            .collect();
        // Walking up and down at the Church of Elleh.
        let way = 90. * (self.since.elapsed().as_secs_f32() / 8.).sin();
        snapshot.player = (game == Game::EldenRing).then_some(PlayerPosition {
            coords: [-14., 100., 20. + way],
            map: [60, 42, 36, 0],
        });
        snapshot.fights = self.fights();
        snapshot.logging = self.logging;
        snapshot.events = self.events.clone();
        snapshot.values = Section::ALL
            .into_iter()
            .filter(|s| s.available(game))
            .map(|section| {
                let values = catalog::controls(game, section)
                    .iter()
                    .enumerate()
                    .map(|(index, command)| self.value(game, section, index, command))
                    .collect();
                (section, values)
            })
            .collect();
        let gauge = |current: f32, max: f32| {
            Some(Gauge {
                current,
                max,
                fraction_digits: 0,
            })
        };
        let model = match game {
            Game::DarkSouls2 => Some(3330),
            Game::DarkSouls3 => Some(5110),
            Game::EldenRing => Some(2130),
            _ => None,
        };
        if snapshot
            .map
            .as_ref()
            .is_none_or(|map| map.game != game.into())
        {
            snapshot.map = Some(progress(game));
        }
        let fight = Fight::at(self.since.elapsed().as_secs_f32(), self.repeating);
        // Which status effects and damage types it tells about.
        let (status, taken): (&[_], &[_]) = match game {
            Game::EldenRing => (
                &["Poison", "Scarlet Rot", "Bleed", "Frost", "Sleep"],
                &[
                    "Standard",
                    "Slash",
                    "Strike",
                    "Thrust",
                    "Magic",
                    "Fire",
                    "Lightning",
                    "Holy",
                ],
            ),
            Game::DarkSouls3 => (
                &["Poison", "Toxic", "Bleed", "Frost"],
                &[
                    "Standard",
                    "Slash",
                    "Strike",
                    "Thrust",
                    "Magic",
                    "Fire",
                    "Lightning",
                    "Dark",
                ],
            ),
            Game::DarkSouls2 => (
                &["Poison", "Toxic", "Bleed"],
                &["Magic", "Lightning", "Fire", "Dark"],
            ),
            _ => (&[], &[]),
        };
        let has_effects = !matches!(game, Game::DarkSouls2 | Game::Bloodborne);
        snapshot.target = Some(Target {
            model,
            think_param: None,
            name: "Mock target".into(),
            health: gauge((6000. * fight.health).round(), 6000.),
            poise: gauge(38., 90.),
            posture: (game == Game::DarkSouls2)
                .then(|| gauge(120., 300.))
                .flatten(),
            resistances: if game == Game::DarkSouls1 {
                veyveytool_core::ds1_practice::Meter::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(i, kind)| ResistanceMeter {
                        label: kind.label(),
                        kind: Some(kind),
                        gauge: gauge(40. + i as f32 * 15., 200.),
                        immune: i == 4,
                    })
                    .collect()
            } else {
                (status.iter().enumerate())
                    .map(|(i, label)| ResistanceMeter {
                        label,
                        kind: None,
                        gauge: gauge(i as f32 * 60., 400.),
                        immune: i == 4,
                    })
                    .collect()
            },
            defenses: (taken.iter().copied())
                .zip([0.9, 0.7, 1.1, 0.9, 0.8, 1.2, 0.8, 0.6])
                .collect(),
            effects: if has_effects {
                vec![
                    Effect {
                        id: 90020,
                        time_left: None,
                    },
                    Effect {
                        id: 4500,
                        time_left: Some(23.5),
                    },
                ]
            } else {
                Vec::new()
            },
            // DSR: Capra Demon's battle script and act numbers, so the act
            // list links to real AI in Bosses & AI.
            acts: if game == Game::DarkSouls1 {
                vec![1, 2, 4, 7, 8]
            } else {
                vec![3000, 3010, 3020]
            },
            battle_id: Some(if game == Game::DarkSouls1 { 224000 } else { 1 }),
            repeating_act: self.repeating,
            timer: Some(12.4),
            // Dark Souls only tells the animation, Dark Souls II only the act.
            last_act: (game != Game::DarkSouls1).then(|| fight.act.to_string()),
            act: (!status.is_empty()).then_some(fight.act),
            animation: (game != Game::DarkSouls2).then(|| fight.animation.to_string()),
            distance: Some(fight.distance),
            // Elden Ring doesn't tell.
            angle: (game != Game::EldenRing).then_some(fight.angle),
            phases: phases(game, self.phase),
        });
        if game == Game::DarkSouls1 {
            snapshot.ds1_soul_level = Some(42);
            snapshot.ds1_settings.skin = self.skin.clone();
            snapshot.ds1_skin = self.skin_color;
        }
        snapshot.diagnostics = vec![
            ("Mode", "Mock attachment (no game memory is touched)".into()),
            ("Process", format!("{game}")),
            ("PID", "4242".into()),
        ];
    }

    /// Handle a request locally. Returns `None` when it must reach the real
    /// service, otherwise the status message to show.
    pub(super) fn handle(&mut self, request: &Request, game: Game) -> Option<String> {
        Some(match request {
            // Settings changes touch no game memory, so they persist as usual.
            Request::Game(_)
            | Request::StartupSpawn(..)
            | Request::Preset(_, veyveytool_core::library::presets::Command::Edit(_)) => {
                return None;
            }
            Request::Preset(_, veyveytool_core::library::presets::Command::Run(_, name)) => {
                format!("Mock: ran {name}")
            }
            Request::Fights(action) => {
                use veyveytool_core::fights::Action;
                match action {
                    Action::Record(on) => {
                        self.recording = on.then(std::time::Instant::now);
                        self.recording_in = self.fight_category;
                    }
                    Action::Mode(mode) => self.fight_mode = *mode,
                    Action::Retry => {}
                }
                format!("Mock: {}", request.acknowledgement(game))
            }
            Request::ErFlask(_) => {
                format!("Mock: {}", request.acknowledgement(game))
            }
            Request::Scan | Request::Attach(_) => {
                self.attached = true;
                "Mock: attached".into()
            }
            Request::SaveSettings(game, settings) => self.load_save(*game, settings),
            Request::Detach => {
                let mut keeper = std::mem::take(&mut self.keeper);
                keeper.let_go(true, &mut Values(self, game));
                self.keeper = keeper;
                self.attached = false;
                "Mock: detached".into()
            }
            Request::RepeatAct(act)
            | Request::Ds1Practice(veyveytool_core::ds1_practice::Action::RepeatAct(act)) => {
                self.repeating = *act;
                match act {
                    Some(a) => format!("Mock: repeating act {a}"),
                    None => "Mock: stopped repeating".into(),
                }
            }
            Request::ForcePhase(name) => {
                self.phase = Some(name);
                format!("Mock: {}", request.acknowledgement(game))
            }
            Request::Ds1Practice(veyveytool_core::ds1_practice::Action::Skin(action)) => {
                use veyveytool_core::ds1_skin::Action as Skin;
                match *action {
                    Skin::Set(color) => self.skin_color = Some(color),
                    Skin::Randomize => self.skin_color = Some(self.skin.pick()),
                    Skin::Original => self.skin_color = None,
                    _ => {}
                }
                action.edit(&mut self.skin);
                format!("Mock: {}", request.acknowledgement(game))
            }
            Request::Control {
                section,
                index,
                input,
                clear,
            } => {
                let Some(command) = catalog::controls(game, *section).get(*index) else {
                    return Some("Mock: unknown control".into());
                };
                if let Some(key) = command.key() {
                    self.keeper.by_hand(game, key);
                }
                let key = key(game, *section, *index);
                let current = self
                    .value(game, *section, *index, command)
                    .unwrap_or_default();
                match command {
                    Command::Toggle(_) => {
                        let next = if current == "On" { "Off" } else { "On" };
                        self.values.insert(key, next.into());
                        format!("Mock: {command} {next}")
                    }
                    Command::Unit(_) => format!("Mock: ran {command}"),
                    _ if *clear => {
                        self.values.insert(key, "Off".into());
                        format!("Mock: {command} off")
                    }
                    _ if input.trim().is_empty() => format!("Mock: enter a value for {command}"),
                    _ => {
                        self.values.insert(key, input.trim().into());
                        format!("Mock: {command} = {}", input.trim())
                    }
                }
            }
            Request::Increment {
                section,
                index,
                amount,
            } => {
                let Some(command) = catalog::controls(game, *section).get(*index) else {
                    return Some("Mock: unknown control".into());
                };
                let current = self
                    .value(game, *section, *index, command)
                    .and_then(|v| v.parse::<i64>().ok())
                    .unwrap_or(0);
                let next = (current + i64::from(*amount)).max(0);
                self.values
                    .insert(key(game, *section, *index), next.to_string());
                format!("Mock: {command} = {next}")
            }
            Request::Event(action) => {
                use veyveytool_core::events::Action as Log;
                match action {
                    Log::Toggle => {
                        self.logging = !self.logging;
                        if self.logging {
                            // Made-up flags, enough to scroll through.
                            let start = 1_700_000_000_000i64;
                            let events = std::sync::Arc::make_mut(&mut self.events);
                            for i in 0..500u32 {
                                events.push(veyveytool_core::events::EventRow {
                                    at_ms: start + i64::from(i) * 1500,
                                    flag: [11010000u32, 11010001, 13000800][i as usize % 3] + i / 3,
                                    state: i % 2 == 0,
                                });
                            }
                        }
                    }
                    Log::Clear => self.events = Default::default(),
                    Log::Exclude(flag) => {
                        std::sync::Arc::make_mut(&mut self.events).retain(|r| r.flag != *flag)
                    }
                    Log::Duplicates | Log::Export => {}
                }
                format!(
                    "Mock: event logging {}",
                    if self.logging { "on" } else { "off" }
                )
            }
            _ => "Mock: action simulated".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Game, Mock, Request, library, progress};
    use veyveytool_core::game::eldenring::flask::Action;

    #[test]
    fn places_on_the_map_have_been_read() {
        let pack = library::pack(Game::EldenRing.into()).unwrap();
        let progress = progress(Game::EldenRing);
        let read = |place: &str| {
            let mut all = progress.observations.iter();
            all.any(|seen| seen.place.pack_id == pack.id && seen.place.place_id == place)
        };
        let boss = pack
            .places
            .iter()
            .find(|place| place.name == "Godrick the Grafted");
        assert!(read(&boss.unwrap().id));
    }

    #[test]
    fn flask_requests_stay_in_mock_mode() {
        let mut mock = Mock::new();
        for (action, status) in [
            (Action::Upgrade, "Mock: Requested flask upgrade"),
            (Action::AddCharge, "Mock: Requested another flask charge"),
            (Action::Allot, "Mock: Opened Allot Flasks"),
        ] {
            let response = mock.handle(&Request::ErFlask(action), Game::EldenRing);
            assert_eq!(response.as_deref(), Some(status));
        }
    }

    #[test]
    fn skin_changes_stay_in_mock_mode() {
        use veyveytool_core::{ds1_practice, ds1_skin::Action as Skin};
        let mut mock = Mock::new();
        let mut send = |action| {
            let request = Request::Ds1Practice(ds1_practice::Action::Skin(action));
            assert!(mock.handle(&request, Game::DarkSouls1).is_some());
            (mock.skin.clone(), mock.skin_color)
        };
        assert!(send(Skin::ToggleRandom).0.random);
        let (settings, color) = send(Skin::Set([255, 0, 255]));
        assert!(!settings.random);
        assert_eq!(color, Some([255, 0, 255]));
        assert!(send(Skin::ToggleRandom).0.random);
        let (settings, color) = send(Skin::ToggleRandom);
        assert!(!settings.random);
        assert_eq!(color, Some([255, 0, 255]));
        assert!(send(Skin::ToggleRandom).0.random);
        let (settings, color) = send(Skin::Original);
        assert!(!settings.random);
        assert_eq!(color, None);
    }
}
