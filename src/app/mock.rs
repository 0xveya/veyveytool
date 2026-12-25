//! Fake "attached" backend for previewing and testing the attached UI without
//! a running game. Enable with `--mock` or `VEYVEYTOOL_MOCK=1`.
//!
//! Control requests are applied to local state instead of game memory; game
//! switches still go to the real service so search indexes stay correct.

use super::*;
use std::collections::HashMap;
use veyveytool_core::{
    game::{Command, ValCmd},
    save_settings::{self, Keeper},
    target::{Effect, Gauge, ResistanceMeter, Target},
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
    skin: veyveytool_core::ds1_skin::Settings,
    skin_color: Option<veyveytool_core::ds1_skin::Rgb>,
    logging: bool,
    events: std::sync::Arc<Vec<veyveytool_core::events::EventRow>>,
    keeper: Keeper,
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
            skin: Default::default(),
            skin_color: None,
            logging: false,
            events: Default::default(),
            keeper: Keeper::default(),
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
            Command::Value(ValCmd::ActArray(_)) => String::new(),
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
        snapshot.player_effects = if game == Game::EldenRing {
            [(3450, None), (110, Some(12.4)), (1680, Some(41.))]
                .map(|(id, time_left)| Effect { id, time_left })
                .to_vec()
        } else {
            Vec::new()
        };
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
        snapshot.target = Some(Target {
            model: None,
            think_param: None,
            name: "Mock target".into(),
            health: gauge(4174., 6000.),
            poise: gauge(38., 90.),
            posture: (game == Game::EldenRing)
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
            } else if game == Game::EldenRing {
                ["Poison", "Scarlet Rot", "Bleed", "Frost", "Sleep"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, label)| ResistanceMeter {
                        label,
                        kind: None,
                        gauge: gauge(i as f32 * 60., 400.),
                        immune: i == 4,
                    })
                    .collect()
            } else {
                Vec::new()
            },
            defenses: if game == Game::EldenRing {
                vec![
                    ("Standard", 0.9),
                    ("Slash", 0.9),
                    ("Strike", 1.1),
                    ("Thrust", 0.9),
                    ("Magic", 0.8),
                    ("Fire", 1.2),
                    ("Lightning", 0.8),
                    ("Holy", 0.6),
                ]
            } else {
                Vec::new()
            },
            effects: if game == Game::EldenRing {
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
            last_act: Some("3010".into()),
            animation: Some("Attack 3010".into()),
            distance: Some(6.2),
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
            | Request::ErPreset(veyveytool_core::library::presets::Command::Edit(_)) => {
                return None;
            }
            Request::ErPreset(veyveytool_core::library::presets::Command::Run(_, name)) => {
                format!("Mock: ran {name}")
            }
            Request::ErFlask(_) => format!("Mock: {}", request.acknowledgement(game)),
            Request::Scan | Request::Attach(_) => {
                self.attached = true;
                "Mock: attached".into()
            }
            Request::SaveSettings(game, settings) => self.load_save(*game, settings),
            Request::Detach => {
                let mut keeper = std::mem::take(&mut self.keeper);
                keeper.let_go(&mut Values(self, game));
                self.keeper = keeper;
                self.attached = false;
                "Mock: detached".into()
            }
            Request::Ds1Practice(veyveytool_core::ds1_practice::Action::RepeatAct(act)) => {
                self.repeating = *act;
                match act {
                    Some(a) => format!("Mock: repeating act {a}"),
                    None => "Mock: stopped repeating".into(),
                }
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
    use super::{Game, Mock, Request};
    use veyveytool_core::game::eldenring::flask::Action;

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
