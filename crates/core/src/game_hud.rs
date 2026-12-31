//! What stays over a game beside its panel, and where all of it is.
use crate::{config, route::game_id, service::Snapshot, target::Gauge};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use veyveytool_games::Game;

pub(crate) const FILE: &str = "game-panel.toml";

/// Something the game knows that can be shown all the time.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Value {
    PlayTime,
    Position,
    Area,
    TargetHealth,
    TargetPoise,
    TargetPosture,
    TargetDistance,
    TargetAnimation,
    TargetAct,
}

impl Value {
    pub const ALL: [Self; 9] = [
        Self::PlayTime,
        Self::Position,
        Self::Area,
        Self::TargetHealth,
        Self::TargetPoise,
        Self::TargetPosture,
        Self::TargetDistance,
        Self::TargetAnimation,
        Self::TargetAct,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::PlayTime => "Play time",
            Self::Position => "Position",
            Self::Area => "Area",
            Self::TargetHealth => "Target health",
            Self::TargetPoise => "Target poise",
            Self::TargetPosture => "Target posture",
            Self::TargetDistance => "Target distance",
            Self::TargetAnimation => "Target animation",
            Self::TargetAct => "Target act",
        }
    }

    /// By the name in its file.
    pub fn of_name(name: &str) -> Option<Self> {
        let named =
            |value: &Self| toml::Value::try_from(value).is_ok_and(|own| own.as_str() == Some(name));
        Self::ALL.into_iter().find(named)
    }

    /// Only one of the games has a posture that can break.
    pub fn is_for(self, game: Game) -> bool {
        self != Self::TargetPosture || game == Game::EldenRing
    }

    /// What it is right now, if the game says so.
    pub fn read(self, now: &Snapshot) -> Option<String> {
        let gauge = |gauge: &Gauge| {
            let digits = gauge.fraction_digits;
            format!("{:.digits$} / {:.digits$}", gauge.current, gauge.max)
        };
        let target = now.target.as_ref();
        match self {
            Self::PlayTime => now.hits.play_time.map(|ms| {
                let seconds = ms / 1000;
                let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
                format!("{hours}:{minutes:02}:{:02}", seconds % 60)
            }),
            Self::Position => {
                let [x, y, z] = now.player.as_ref()?.coords;
                Some(format!("{x:.2}  {y:.2}  {z:.2}"))
            }
            Self::Area => {
                let map = now.player.as_ref()?.map;
                // While the game is loading.
                let [a, b, c, d] = (map != [u8::MAX; 4]).then_some(map)?;
                Some(format!("m{a:02}_{b:02}_{c:02}_{d:02}"))
            }
            Self::TargetHealth => target?.health.as_ref().map(gauge),
            Self::TargetPoise => target?.poise.as_ref().map(gauge),
            Self::TargetPosture => target?.posture.as_ref().map(gauge),
            Self::TargetDistance => target?.distance.map(|meters| format!("{meters:.1} m")),
            Self::TargetAnimation => target?.animation.clone(),
            Self::TargetAct => {
                let target = target?;
                (target.act.map(|act| act.to_string())).or_else(|| target.last_act.clone())
            }
        }
    }
}

/// Where windows and pieces are. Builds that don't draw in games keep what
/// another one wrote.
#[cfg(feature = "overlay")]
pub type Places = veyveytool_panel::Arrangement;
#[cfg(not(feature = "overlay"))]
pub type Places = toml::Table;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Hud {
    /// Show the splits around the one the run is at.
    pub run: bool,
    /// Name the practice changes and viewers that are on.
    pub list: bool,
    /// Say them as a short code that `veyveytool decode` reads.
    pub code: bool,
    pub values: BTreeSet<Value>,
    #[serde(flatten)]
    #[cfg_attr(not(feature = "overlay"), schemars(skip))]
    pub places: Places,
}

/// One for each game, by its id.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(transparent)]
pub struct Huds(#[schemars(schema_with = "crate::settings::by_game::<Hud>")] BTreeMap<String, Hud>);

impl Huds {
    pub fn load() -> Result<Self> {
        config::load(FILE)
    }

    /// With what `init.lua` sets now instead of what it did `before`.
    pub fn load_again(&self, before: &config::Layer) -> Result<Self> {
        config::load_again(FILE, self, before)
    }

    pub fn save(&self) -> Result<()> {
        config::save(FILE, self)
    }

    pub fn of(&self, game: Game) -> Hud {
        self.0.get(game_id(game)).cloned().unwrap_or_default()
    }

    pub fn change(&mut self, game: Game, change: impl FnOnce(&mut Hud)) {
        change(self.0.entry(game_id(game).to_owned()).or_default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_keeps_everything_of_each_game() {
        let text = r#"
[elden-ring]
run = true
values = ["position", "target-poise"]

[elden-ring.windows.Player]
x = { side = "end", by = 24.0 }
scale = 1.2

[elden-ring.pieces."What is on"]
y = { side = "middle", by = 0.0 }

[dark-souls-3]
values = ["play-time"]
"#;
        let huds: Huds = toml::from_str(text).unwrap();
        let ring = huds.of(Game::EldenRing);
        assert!(ring.run && ring.values.contains(&Value::TargetPoise));
        assert!(!huds.of(Game::DarkSouls3).run && !ring.list && !ring.code);
        assert_eq!(huds.of(Game::DarkSouls1), Hud::default());
        let again: Huds = toml::from_str(&toml::to_string(&huds).unwrap()).unwrap();
        assert_eq!(again, huds);
        #[cfg(feature = "overlay")]
        assert_eq!(ring.places.windows["Player"].scale, 1.2);
    }

    #[test]
    fn values_are_known_by_their_names() {
        for value in Value::ALL {
            let name = toml::Value::try_from(value).unwrap();
            assert_eq!(Value::of_name(name.as_str().unwrap()), Some(value));
        }
        assert_eq!(Value::of_name("fps"), None);
    }

    #[test]
    fn nothing_is_shown_of_a_game_that_says_nothing() {
        let now = Snapshot::default();
        assert!(Value::ALL.iter().all(|value| value.read(&now).is_none()));
    }
}
