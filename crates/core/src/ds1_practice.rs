//! Frontend-owned Dark Souls Remastered practice preferences and session state.
use crate::config;
use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub(crate) const FILE: &str = "darksouls1-practice.toml";
pub(crate) const WINDOW_FILE: &str = "darksouls1-window.toml";
pub const HEAL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(64);

#[derive(Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct WindowGeometry {
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

impl Default for WindowGeometry {
    fn default() -> Self {
        Self {
            width: 1100.,
            height: 720.,
            maximized: false,
        }
    }
}

impl WindowGeometry {
    pub fn load() -> Result<Self> {
        config::load(WINDOW_FILE)
    }
    pub fn save(&self) -> Result<()> {
        config::save(WINDOW_FILE, self)
    }
    pub fn dimensions(&self) -> (f32, f32) {
        if !self.width.is_finite() || !self.height.is_finite() {
            return (1100., 720.);
        }
        (
            self.width.clamp(680., 3840.),
            self.height.clamp(440., 2160.),
        )
    }
}

#[derive(
    Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Meter {
    Health,
    Poise,
    Poison,
    Toxic,
    Bleed,
}

impl Meter {
    pub const ALL: [Self; 5] = [
        Self::Health,
        Self::Poise,
        Self::Poison,
        Self::Toxic,
        Self::Bleed,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Health => "Health",
            Self::Poise => "Poise",
            Self::Poison => "Poison",
            Self::Toxic => "Toxic",
            Self::Bleed => "Bleed",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Settings {
    pub heal_over_time: bool,
    pub auto_new_game_seven: bool,
    /// Older builds kept the new-game weapon here, with no way to switch it
    /// off besides clearing it. It now lives in [`crate::startup_spawn`];
    /// [`Settings::load`] moves it there and saving drops it from this file.
    #[serde(rename = "auto_weapon", skip_serializing)]
    #[schemars(skip)]
    legacy_auto_weapon: Option<u32>,
    pub include_vitals: bool,
    pub target_polling: bool,
    pub global_hotkeys: bool,
    pub resistance_overlay: bool,
    pub visible_dark_areas: bool,
    pub always_on_top: bool,
    /// Practice locks on with a virtual gamepad (right stick click) instead
    /// of the keyboard (Q, after focusing the game).
    #[serde(default)]
    pub gamepad_lock_on: bool,
    #[schemars(schema_with = "by_shortcut")]
    pub hotkeys: std::collections::BTreeMap<String, String>,
    pub act_names: std::collections::BTreeMap<String, String>,
    pub meters: BTreeSet<Meter>,
    pub sticky_flags: BTreeSet<String>,
    pub skin: crate::ds1_skin::Settings,
}

fn by_shortcut(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let names = crate::hotkey::SHORTCUTS.iter().map(|(name, _)| *name);
    crate::settings::by_name::<String>(names, generator)
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            heal_over_time: false,
            auto_new_game_seven: false,
            legacy_auto_weapon: None,
            include_vitals: false,
            target_polling: true,
            global_hotkeys: true,
            resistance_overlay: false,
            visible_dark_areas: false,
            always_on_top: false,
            gamepad_lock_on: false,
            hotkeys: Default::default(),
            act_names: Default::default(),
            meters: Meter::ALL.into(),
            sticky_flags: BTreeSet::new(),
            skin: Default::default(),
        }
    }
}

impl Settings {
    pub fn act_name(&self, battle_id: u32, act: u32) -> Option<&str> {
        self.act_names
            .get(&format!("{battle_id}:{act}"))
            .map(String::as_str)
    }

    pub fn name_act(&mut self, battle_id: u32, act: u32, name: &str) -> Result<()> {
        let name = name.trim();
        anyhow::ensure!(
            name.chars().count() <= 64 && !name.chars().any(char::is_control),
            "Use up to 64 characters without control characters"
        );
        let key = format!("{battle_id}:{act}");
        if name.is_empty() {
            self.act_names.remove(&key);
        } else {
            self.act_names.insert(key, name.into());
        }
        Ok(())
    }

    pub fn load() -> Result<Self> {
        let mut settings: Self = config::load(FILE)?;
        if let Some(item) = settings.legacy_auto_weapon.take() {
            crate::startup_spawn::migrate_legacy(veyveytool_games::Game::DarkSouls1, item)?;
            settings.save()?;
        }
        Ok(settings)
    }

    pub fn save(&self) -> Result<()> {
        config::save(FILE, self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vitals {
    pub hp: u32,
    pub stamina: u32,
}

#[derive(Default)]
pub struct Session {
    pub saved_vitals: [Option<Vitals>; 2],
    saved_blocks: [Option<u32>; 2],
    desired_speed: Option<f32>,
    acts: Option<(u32, Vec<u32>)>,
}

impl Session {
    /// Toggle animation speed between 1× and the most recently selected speed.
    pub fn toggle_speed(&mut self, current: f32) -> f32 {
        if (current - 1.0).abs() >= 0.001 {
            self.desired_speed = Some(current);
            1.0
        } else {
            self.desired_speed.unwrap_or(1.0)
        }
    }

    /// Restore vitals only when both capture and current preferences include them.
    pub fn vitals(&self, slot: usize, include: bool) -> Option<Vitals> {
        include
            .then(|| self.saved_vitals.get(slot).copied().flatten())
            .flatten()
    }
}

pub fn healed_hp(current: u32, max: u32) -> u32 {
    if current >= max {
        current
    } else {
        current
            .saturating_add((f64::from(max) * 0.033) as u32)
            .min(max)
    }
}

pub fn adjusted_speed(current: f32, increase: bool) -> f32 {
    (current + if increase { 0.25 } else { -0.25 }).clamp(0.0, 10.0)
}

#[derive(Clone, Copy, Debug)]
pub enum Preference {
    HealOverTime,
    AutoNewGameSeven,
    IncludeVitals,
    TargetPolling,
    GlobalHotkeys,
    ResistanceOverlay,
    VisibleDarkAreas,
    AlwaysOnTop,
    GamepadLockOn,
    Meter(Meter),
}

impl Preference {
    pub const ALL: [Self; 9] = [
        Self::HealOverTime,
        Self::AutoNewGameSeven,
        Self::IncludeVitals,
        Self::TargetPolling,
        Self::GlobalHotkeys,
        Self::ResistanceOverlay,
        Self::VisibleDarkAreas,
        Self::AlwaysOnTop,
        Self::GamepadLockOn,
    ];

    /// The control that this one sets along with others.
    pub fn control(self) -> Option<&'static str> {
        matches!(self, Self::VisibleDarkAreas).then_some("filter-override")
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::HealOverTime => "Heal over time",
            Self::AutoNewGameSeven => "Set NG cycle to 7 on new game",
            Self::IncludeVitals => "Include HP and stamina in position slots",
            Self::TargetPolling => "Poll target",
            Self::GlobalHotkeys => "Enable global command hotkeys",
            Self::ResistanceOverlay => "Show resistance overlay",
            Self::VisibleDarkAreas => "Visible dark areas preset",
            Self::AlwaysOnTop => "Float above a windowed game (Niri)",
            Self::GamepadLockOn => "Practice locks on with a virtual gamepad (Linux)",
            Self::Meter(meter) => meter.label(),
        }
    }

    pub fn enabled(self, settings: &Settings) -> bool {
        match self {
            Self::HealOverTime => settings.heal_over_time,
            Self::AutoNewGameSeven => settings.auto_new_game_seven,
            Self::IncludeVitals => settings.include_vitals,
            Self::TargetPolling => settings.target_polling,
            Self::GlobalHotkeys => settings.global_hotkeys,
            Self::ResistanceOverlay => settings.resistance_overlay,
            Self::VisibleDarkAreas => settings.visible_dark_areas,
            Self::AlwaysOnTop => settings.always_on_top,
            Self::GamepadLockOn => settings.gamepad_lock_on,
            Self::Meter(meter) => settings.meters.contains(&meter),
        }
    }

    fn toggle(self, settings: &mut Settings) {
        match self {
            Self::HealOverTime => settings.heal_over_time = !settings.heal_over_time,
            Self::AutoNewGameSeven => settings.auto_new_game_seven = !settings.auto_new_game_seven,
            Self::IncludeVitals => settings.include_vitals = !settings.include_vitals,
            Self::TargetPolling => settings.target_polling = !settings.target_polling,
            Self::GlobalHotkeys => settings.global_hotkeys = !settings.global_hotkeys,
            Self::ResistanceOverlay => settings.resistance_overlay = !settings.resistance_overlay,
            Self::VisibleDarkAreas => settings.visible_dark_areas = !settings.visible_dark_areas,
            Self::AlwaysOnTop => settings.always_on_top = !settings.always_on_top,
            Self::GamepadLockOn => settings.gamepad_lock_on = !settings.gamepad_lock_on,
            Self::Meter(meter) => {
                if !settings.meters.remove(&meter) {
                    settings.meters.insert(meter);
                }
            }
        }
        if matches!(self, Self::ResistanceOverlay) {
            for meter in [Meter::Poise, Meter::Poison, Meter::Toxic, Meter::Bleed] {
                if settings.resistance_overlay {
                    settings.meters.insert(meter);
                } else {
                    settings.meters.remove(&meter);
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub enum Action {
    Toggle(Preference),
    ToggleSpeed,
    AdjustSpeed(bool),
    RepeatAct(Option<u32>),
    NameAct {
        battle_id: u32,
        act: u32,
        name: String,
    },
    AdjustTargetSpeed(bool),
    TargetHp(u32),
    WarpSelected,
    ReadEvent(u32),
    WriteEvent(u32, bool),
    SetHotkey {
        index: usize,
        combination: String,
        replace: bool,
    },
    /// The keys of all shortcuts, by name. Works with any game selected.
    Shortcuts(std::collections::BTreeMap<String, String>),
    ApplyNiri {
        remove: bool,
    },
    ExportHotkeys,
    Skin(crate::ds1_skin::Action),
}

pub struct Runtime {
    pub settings: Settings,
    pub session: Session,
    tracker: veyveytool_games::darksouls1::state::StateTracker,
    pending_load: bool,
    pending_new_game: bool,
    pending_visible: Option<bool>,
    pending_transition: Option<std::time::Instant>,
    pub last_event: Option<(u32, bool)>,
    pub notice: Option<String>,
    pub skin: crate::ds1_skin::Session,
}

impl Runtime {
    /// Takes over settings that are in another layer than `before`.
    pub(crate) fn read_layer(&mut self, before: &config::Layer) -> Result<()> {
        let settings = config::load_again(FILE, &self.settings, before)?;
        if settings.visible_dark_areas != self.settings.visible_dark_areas {
            self.pending_visible = Some(settings.visible_dark_areas);
        }
        if settings.gamepad_lock_on && !self.settings.gamepad_lock_on {
            prepare_lock_on_pad();
        }
        let polling = settings.target_polling;
        let is_other = polling != self.settings.target_polling;
        self.settings = settings;
        if is_other {
            self.set_target_polling(polling)?;
        }
        Ok(())
    }

    pub fn new(mut settings: Settings) -> Self {
        settings.sticky_flags.remove("disable-events");
        if settings.gamepad_lock_on {
            prepare_lock_on_pad();
        }
        Self {
            settings,
            session: Session::default(),
            tracker: Default::default(),
            pending_load: false,
            pending_new_game: false,
            pending_visible: None,
            pending_transition: None,
            last_event: None,
            notice: None,
            skin: Default::default(),
        }
    }

    pub fn reset(&mut self) {
        self.session = Session::default();
        self.tracker = Default::default();
        self.pending_load = false;
        self.pending_new_game = false;
        self.pending_visible = None;
        self.pending_transition = None;
        self.last_event = None;
        self.notice = None;
        self.skin = Default::default();
    }

    /// Practice needs a captured target. Without one, press lock-on (Q on
    /// the keyboard after focusing the game, or the virtual gamepad's right
    /// stick) and wait for the target hook to capture the enemy.
    pub fn ensure_target(&mut self) -> Result<()> {
        use veyveytool_games::darksouls1::target;
        if target::pointer().is_ok() {
            return Ok(());
        }
        if !self.settings.target_polling {
            self.set_target_polling(true)?;
        }
        // Games ignore input while unfocused: bring the game forward first.
        let _ = crate::agent::focus_game(veyveytool_games::Game::DarkSouls1);
        std::thread::sleep(std::time::Duration::from_millis(250));
        if self.settings.gamepad_lock_on {
            crate::input::send_pad(&crate::input::parse_pad(&["rs".to_owned()])?)?;
        } else {
            crate::input::send(&crate::input::parse(&["q".to_owned()])?)?;
        }
        let mut locked = false;
        for _ in 0..25 {
            if target::pointer().is_ok() {
                locked = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let _ = crate::agent::focus_self();
        if locked {
            return Ok(());
        }
        anyhow::bail!(
            "Nothing was locked on: stand near the enemy and press Practice again, or lock on yourself"
        )
    }

    pub fn apply(&mut self, action: Action) -> Result<()> {
        use veyveytool_game::command::ValueCommand;
        use veyveytool_games::darksouls1 as ds1;
        self.notice = None;
        if matches!(
            action,
            Action::ToggleSpeed
                | Action::AdjustSpeed(_)
                | Action::RepeatAct(Some(_))
                | Action::AdjustTargetSpeed(_)
                | Action::TargetHp(_)
        ) {
            ds1::state::snapshot()?.ensure_ready()?;
        }
        match action {
            Action::NameAct {
                battle_id,
                act,
                name,
            } => {
                let mut settings = self.settings.clone();
                settings.name_act(battle_id, act, &name)?;
                settings.save()?;
                self.settings = settings;
            }
            Action::SetHotkey {
                index,
                combination,
                replace,
            } => {
                let mut settings = self.settings.clone();
                crate::ds1_hotkeys::set(&mut settings.hotkeys, index, &combination, replace)?;
                settings.save()?;
                self.settings = settings;
            }
            Action::Shortcuts(hotkeys) => {
                let mut settings = self.settings.clone();
                settings.hotkeys = hotkeys;
                settings.save()?;
                self.settings = settings;
            }
            Action::ApplyNiri { remove } => {
                self.notice = Some(crate::ds1_hotkeys::apply(&self.settings, remove)?);
            }
            Action::ExportHotkeys => {
                self.notice = Some(format!(
                    "Exported {}",
                    crate::ds1_hotkeys::export(&self.settings)?.display()
                ));
            }
            Action::ReadEvent(id) => self.last_event = Some((id, ds1::event::get_event(id)?)),
            Action::WriteEvent(id, state) => {
                ds1::event::set_event(id, state)?;
                self.last_event = Some((id, ds1::event::get_event(id)?));
            }
            Action::Toggle(preference) => {
                if matches!(preference, Preference::TargetPolling) {
                    return self.set_target_polling(!self.settings.target_polling);
                }
                let mut settings = self.settings.clone();
                preference.toggle(&mut settings);
                settings.save()?;
                self.settings = settings;
                if matches!(preference, Preference::VisibleDarkAreas) {
                    self.pending_visible = Some(self.settings.visible_dark_areas);
                }
                if matches!(preference, Preference::GamepadLockOn) && self.settings.gamepad_lock_on
                {
                    prepare_lock_on_pad();
                }
            }
            Action::WarpSelected => anyhow::bail!("Choose a destination in Travel first"),
            Action::TargetHp(percent) => {
                anyhow::ensure!(percent <= 100, "Target HP percentage must be 0..100");
                ds1::target::TargetHp.set(
                    (u64::from(ds1::target::TargetMaxHp.get()?) * u64::from(percent) / 100) as u32,
                )?;
            }
            Action::AdjustTargetSpeed(increase) => ds1::target::TargetSpeed
                .set(adjusted_speed(ds1::target::TargetSpeed.get()?, increase).min(5.0))?,
            Action::RepeatAct(act) => ds1::target::repeat_act(act)?,
            Action::ToggleSpeed => {
                let speed = self
                    .session
                    .toggle_speed(ds1::player::AnimationSpeed.get()?);
                ds1::player::AnimationSpeed.set(speed)?;
            }
            Action::AdjustSpeed(increase) => ds1::player::AnimationSpeed
                .set(adjusted_speed(ds1::player::AnimationSpeed.get()?, increase))?,
            Action::Skin(action) => {
                if matches!(action, crate::ds1_skin::Action::Reload) {
                    ds1::state::snapshot()?.ensure_ready()?;
                    self.begin_transition(false)?;
                }
                let mut settings = self.settings.clone();
                self.notice = Some(self.skin.apply(action, &mut settings.skin)?);
                if settings.skin != self.settings.skin {
                    // A read-only settings file must not keep the randomizer running.
                    if self.settings.skin.random && !settings.skin.random {
                        self.settings.skin.random = false;
                    }
                    settings.save()?;
                    self.settings = settings;
                }
            }
        }
        Ok(())
    }

    pub fn execute_control(
        &mut self,
        command: &'static veyveytool_games::Command,
        input: &str,
        clear: bool,
    ) -> Result<()> {
        self.execute_prepared(command, Some("toggle"), || {
            crate::connection::execute(command, input, clear)
        })
    }

    fn set_target_polling(&mut self, enabled: bool) -> Result<()> {
        use veyveytool_game::command::ToggleCommand;
        use veyveytool_games::{Game, attached, darksouls1::target};
        let mut settings = self.settings.clone();
        settings.target_polling = enabled;
        settings.sticky_flags.remove("save-target-hook");
        settings.save()?;
        self.settings = settings;
        if attached::game().ok() == Some(Game::DarkSouls1) {
            if !enabled {
                target::repeat_act(None)?;
                if target::pointer().is_ok() {
                    target::TargetNoDamage.set(false)?;
                }
            }
            target::SaveTargetHook.set(enabled)?;
        }
        Ok(())
    }

    pub fn execute_prepared(
        &mut self,
        command: &'static veyveytool_games::Command,
        toggle_value: Option<&str>,
        operation: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        use veyveytool_game::command::{ToggleCommand, ValueCommand};
        use veyveytool_games::{Command, darksouls1 as ds1};
        let key = command.key();
        if key == Some("save-target-hook") {
            let enabled = match toggle_value {
                Some("on") => true,
                Some("off") => false,
                Some("toggle") => !self.settings.target_polling,
                _ => anyhow::bail!("Supply on, off or toggle"),
            };
            return self.set_target_polling(enabled);
        }
        if key == Some("all-no-damage") {
            let desired = match toggle_value {
                Some("on") => true,
                Some("off") => false,
                Some("toggle") => {
                    !(self.settings.sticky_flags.contains("all-no-damage")
                        || ds1::player::AllNoDamage.is()?)
                }
                _ => anyhow::bail!("Supply on, off or toggle"),
            };
            let mut settings = self.settings.clone();
            if desired {
                settings.sticky_flags.insert("all-no-damage".into());
            } else {
                settings.sticky_flags.remove("all-no-damage");
            }
            settings.save()?;
            self.settings = settings;
            let snapshot = ds1::state::snapshot()?;
            ds1::player::AllNoDamage
                .set(desired && snapshot.ready && self.pending_transition.is_none())?;
            return Ok(());
        }
        ds1::state::snapshot()?.ensure_ready()?;
        anyhow::ensure!(
            self.pending_transition.is_none(),
            "Wait for the game to finish loading"
        );
        let save_slot = match key {
            Some("save-position") => Some(0),
            Some("save-position2") => Some(1),
            _ => None,
        };
        let vitals = if save_slot.is_some() && self.settings.include_vitals {
            Some(Vitals {
                hp: ds1::player::Hp.get()?,
                stamina: ds1::player::Stamina.get()?,
            })
        } else {
            None
        };
        let saved_block = save_slot
            .map(|_| ds1::travel::position().map(|position| position.block))
            .transpose()?;
        let restore_slot = match key {
            Some("restore-position") => Some(0),
            Some("restore-position2") => Some(1),
            _ => None,
        };
        let restoring_map = restore_slot.is_some_and(|slot| {
            self.session.saved_blocks[slot]
                != ds1::travel::position().ok().map(|position| position.block)
        });
        if matches!(key, Some("warp" | "quitout")) || restoring_map {
            self.begin_transition(!restoring_map)?;
        }
        if let Err(error) = operation() {
            self.transition_failed();
            return Err(error);
        }
        if let Some(slot) = save_slot {
            self.session.saved_vitals[slot] = vitals;
            self.session.saved_blocks[slot] = saved_block;
        }
        if let Some(vitals) =
            restore_slot.and_then(|slot| self.session.vitals(slot, self.settings.include_vitals))
        {
            ds1::player::Hp.set(vitals.hp)?;
            ds1::player::Stamina.set(vitals.stamina)?;
        }
        if let (Some(key), Command::Toggle(toggle)) = (key, command)
            && !key.starts_with("target-")
            && key != "disable-events"
        {
            if toggle.is()? {
                self.settings.sticky_flags.insert(key.into());
            } else {
                self.settings.sticky_flags.remove(key);
            }
            self.settings.save()?;
        }
        Ok(())
    }

    pub fn available_acts(&mut self) -> Result<Vec<u32>> {
        use veyveytool_games::darksouls1::target;
        // Targets without a battle AI component (some NPCs, an enemy while it
        // dies or despawns) have no battle id: the read goes through a null
        // pointer there (Windows reports os error 299 at 0xC0). That just
        // means "no acts", not an error to show on every poll.
        let Ok(id) = target::battle_id() else {
            self.session.acts = None;
            return Ok(Vec::new());
        };
        if self
            .session
            .acts
            .as_ref()
            .is_none_or(|(previous, _)| *previous != id)
        {
            self.session.acts = Some((id, target::available_acts()?));
        }
        Ok(self
            .session
            .acts
            .as_ref()
            .map(|(_, acts)| acts.clone())
            .unwrap_or_default())
    }

    /// Clear damage protection before a serialized travel call can block polling.
    pub fn begin_transition(&mut self, wait_for_unready: bool) -> Result<()> {
        use veyveytool_game::command::ToggleCommand;
        if veyveytool_games::darksouls1::noclip::NoClip.is()? {
            veyveytool_games::darksouls1::noclip::NoClip.set(false)?;
        }
        if self.settings.sticky_flags.remove("no-clip") {
            self.settings.save()?;
        }
        veyveytool_games::darksouls1::player::AllNoDamage.set(false)?;
        self.pending_load = true;
        self.pending_transition = wait_for_unready.then(std::time::Instant::now);
        Ok(())
    }

    pub fn transition_failed(&mut self) {
        self.pending_transition = None;
    }

    pub fn poll(&mut self) -> Result<()> {
        use veyveytool_game::command::{ToggleCommand, ValueCommand};
        use veyveytool_games::{Game, darksouls1 as ds1};
        let Ok(snapshot) = ds1::state::snapshot() else {
            return Ok(());
        };
        let transition = self.tracker.observe(snapshot);
        if transition.unloaded {
            self.skin = Default::default();
            self.session.acts = None;
            self.pending_load = false;
            self.pending_new_game = false;
            let stopped = ds1::target::repeat_act(None);
            let events = ds1::event::DisableEvents.set(false);
            if self.settings.sticky_flags.remove("disable-events") {
                self.settings.save()?;
            }
            stopped.and(events)?;
        }
        self.pending_load |= transition.loaded;
        self.pending_new_game |= transition.new_game;
        if let Some(start) = self.pending_transition {
            if !snapshot.ready {
                self.pending_transition = None;
            } else if start.elapsed() < std::time::Duration::from_secs(2) {
                return Ok(());
            } else {
                self.pending_transition = None;
                anyhow::bail!("Travel did not enter loading; inspect the game before retrying");
            }
        }
        if !snapshot.ready {
            if self.settings.sticky_flags.contains("all-no-damage")
                && ds1::player::AllNoDamage.is()?
            {
                ds1::player::AllNoDamage.set(false)?;
            }
            return Ok(());
        }
        if let Some(visible) = self.pending_visible.take() {
            ds1::utility::set_visible_dark_areas(visible)?;
        }
        if std::mem::take(&mut self.pending_load) {
            self.skin.loaded();
            self.apply_after_load()?;
        }
        if self.settings.sticky_flags.contains("all-no-damage") && !ds1::player::AllNoDamage.is()? {
            ds1::player::AllNoDamage.set(true)?;
        }
        if std::mem::take(&mut self.pending_new_game) {
            let seven = if self.settings.auto_new_game_seven {
                ds1::player::NewGame.set(7)
            } else {
                Ok(())
            };
            // Read the file now rather than keeping a copy: unchecking the
            // spawn anywhere (window, CLI, another veyveytool) must stop it.
            if let Some(id) = crate::startup_spawn::Settings::load()?
                .get(Game::DarkSouls1)
                .active()
            {
                crate::startup_spawn::spawn(Game::DarkSouls1, id)?;
            }
            seven?;
        }
        self.skin.poll(&self.settings.skin)?;
        if snapshot.loaded && ds1::practice::HealEnemiesOnHit.is()? {
            ds1::practice::process_hits()?;
        }
        if snapshot.loaded && self.settings.heal_over_time {
            let current = ds1::player::Hp.get()?;
            let hp = healed_hp(current, ds1::player::MaxHp.get()?);
            if hp != current {
                ds1::player::Hp.set(hp)?;
            }
        }
        Ok(())
    }

    /// Everything that stays on over a loading screen. One that fails doesn't
    /// keep the others off; the first failure is returned.
    fn apply_after_load(&self) -> Result<()> {
        use veyveytool_game::command::ToggleCommand;
        use veyveytool_games::{Command, Game, commands, darksouls1 as ds1};
        let mut applied = ds1::target::SaveTargetHook.set(self.settings.target_polling);
        if self.settings.visible_dark_areas {
            applied = applied.and(ds1::utility::set_visible_dark_areas(true));
        }
        for key in &self.settings.sticky_flags {
            if key == "all-no-damage" {
                continue;
            }
            if let Some(Command::Toggle(toggle)) = commands(Game::DarkSouls1).get_command(key) {
                let set = toggle.set(true);
                applied = applied.and(set.with_context(|| format!("Turn {key} on again")));
            }
        }
        applied
    }
}

/// Create the virtual gamepad in the background: games need about 4 s to
/// notice a new controller, which would otherwise stall the first lock-on.
fn prepare_lock_on_pad() {
    let _ = std::thread::Builder::new()
        .name("veyveytool-pad".into())
        .spawn(|| {
            if let Err(error) = crate::input::prepare_pad() {
                eprintln!("Prepare the virtual gamepad: {error:#}");
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_can_have_the_control_a_preference_sets() {
        let mut offered = crate::save_settings::offered(veyveytool_games::Game::DarkSouls1);
        let control = Preference::VisibleDarkAreas.control().unwrap();
        assert!(offered.any(|(_, key, _)| key == control));
        assert_eq!(Preference::TargetPolling.control(), None);
    }

    #[test]
    fn act_names_round_trip_per_enemy_and_reset() {
        let mut settings: Settings = toml::from_str("heal_over_time = false").unwrap();
        settings.name_act(410000, 1, "  Opening slash  ").unwrap();
        settings.name_act(254000, 1, "Hollow attack").unwrap();
        let mut restored: Settings = toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
        assert_eq!(restored.act_name(410000, 1), Some("Opening slash"));
        assert_eq!(restored.act_name(254000, 1), Some("Hollow attack"));
        restored.name_act(410000, 1, "").unwrap();
        assert_eq!(restored.act_name(410000, 1), None);
        assert_eq!(restored.act_name(254000, 1), Some("Hollow attack"));
        assert!(restored.name_act(410000, 1, "line\nbreak").is_err());
    }

    #[test]
    fn legacy_auto_weapon_is_read_but_never_written_back() {
        let settings: Settings = toml::from_str("auto_weapon = 1234").unwrap();
        assert_eq!(settings.legacy_auto_weapon, Some(1234));
        // Saving after the move to startup-spawn.toml drops the old key, so a
        // stale copy of this file cannot bring a disabled spawn back.
        let saved = toml::to_string(&settings).unwrap();
        assert!(!saved.contains("auto_weapon"), "{saved}");
    }

    #[test]
    fn healing_and_speed_match_practice_contracts() {
        assert_eq!(HEAL_INTERVAL.as_millis(), 64);
        assert_eq!(healed_hp(100, 1000), 133);
        assert_eq!(healed_hp(999, 1000), 1000);
        assert_eq!(healed_hp(1100, 1000), 1100);
        let mut session = Session::default();
        assert_eq!(session.toggle_speed(0.5), 1.0);
        assert_eq!(session.toggle_speed(1.0), 0.5);
        assert_eq!(adjusted_speed(0.0, false), 0.0);
        assert_eq!(adjusted_speed(1.0, true), 1.25);
        session.saved_vitals[0] = Some(Vitals {
            hp: 100,
            stamina: 90,
        });
        assert!(session.vitals(0, false).is_none());
        assert_eq!(session.vitals(0, true), session.saved_vitals[0]);
        assert!(session.vitals(1, true).is_none());
    }
}
