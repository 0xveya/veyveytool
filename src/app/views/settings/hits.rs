//! The Hits page: what is counted without a key, and the keys for the rest.
use super::*;
use crate::app::{capture::Capture, hits::HitsAction};
use veyveytool_core::{hits::Preferences, own::Own};

/// Where the global hotkeys are in the settings.
pub(super) const HOTKEYS: &str = "global-hotkeys.entries";

/// A switch among the preferences.
type Part = fn(&mut Preferences) -> &mut bool;

impl Desktop {
    pub(super) fn hits_settings(&mut self, cx: &mut Context<Self>) -> Vec<SettingsSection> {
        let hotkeys = self.own_hotkeys(&veyveytool_core::own::HITS, cx);
        let on_screen = "Show what a hotkey did over the game";
        let hotkeys = hotkeys.setting(
            on_screen,
            self.hit_switch(on_screen, |to| &mut to.on_screen, cx),
        );
        let hotkeys = hotkeys.kept("hits.on-screen");
        vec![self.counting_settings(cx).alias("Hits"), hotkeys]
    }

    pub(super) fn panel_settings(&mut self, cx: &mut Context<Self>) -> Vec<SettingsSection> {
        let hotkeys = self.own_hotkeys(&veyveytool_core::own::PANEL, cx);
        let corner = "Split and hits in the corner";
        let closed = SettingsSection::new("While it's closed")
            .setting(corner, self.hit_switch(corner, |to| &mut to.in_game, cx))
            .kept("hits.in-game");
        #[cfg(feature = "overlay")]
        let closed = self.code_setting(closed, cx);
        let mut sections = vec![hotkeys.alias("Game panel")];
        #[cfg(feature = "overlay")]
        sections.push(self.motion_settings(cx));
        sections.push(closed);
        sections
    }

    #[cfg(feature = "overlay")]
    fn motion_settings(&self, cx: &Context<Self>) -> SettingsSection {
        use veyveytool_core::game_panel::{Entrance, Motion, Speed};
        let now = self.game_panel.motion;
        let to = |motion| Action::MovePanel(motion);
        let entrances = Entrance::ALL.map(|entrance| {
            let motion = Motion { entrance, ..now };
            (entrance.label(), motion == now, to(motion))
        });
        let speeds = Speed::ALL.map(|speed| {
            let motion = Motion { speed, ..now };
            (speed.label(), motion == now, to(motion))
        });
        let [animation, speed, dark] = ["Animation", "Speed", "Darken the game"];
        let outlines = "Rainbow outlines";
        let rainbow = to(Motion {
            rainbow: !now.rainbow,
            ..now
        });
        let dims = to(Motion {
            dims: !now.dims,
            ..now
        });
        SettingsSection::new("Opening")
            .setting(
                animation,
                self.setting_choice("panel-entrance", animation, entrances.into(), cx),
            )
            .kept("panel.entrance")
            .setting(
                speed,
                self.setting_choice("panel-speed", speed, speeds.into(), cx),
            )
            .kept("panel.speed")
            .setting(
                dark,
                self.setting_switch("panel-dims", dark, now.dims, dims, cx),
            )
            .kept("panel.dims")
            .setting(
                outlines,
                self.setting_switch("panel-rainbow", outlines, now.rainbow, rainbow, cx),
            )
            .kept("panel.rainbow")
    }

    /// The code that says which practice changes are on, in every game at once.
    /// The panel has a switch for each game.
    #[cfg(feature = "overlay")]
    fn code_setting(&self, section: SettingsSection, cx: &Context<Self>) -> SettingsSection {
        use veyveytool_core::{custom::GAMES, route::game_id};
        let name = "Code of what is on";
        let is_on = self.shows_code();
        let switch = scale::switch("setting-status-code")
            .accessibility_label(name)
            .checked(is_on)
            .on_click(cx.listener(move |this, _, _, cx| this.show_code(!is_on, cx)));
        let paths = GAMES.map(|game| format!("game-panel.{}.code", game_id(game)));
        (paths.iter()).fold(section.setting(name, switch), |row, path| row.kept(path))
    }

    fn hit_switch(
        &self,
        name: &'static str,
        part: Part,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let mut to = self.hits.preferences;
        let is_on = *part(&mut to);
        *part(&mut to) = !is_on;
        let action = Action::Hits(HitsAction::Preferences(to));
        self.setting_switch(name, name, is_on, action, cx)
    }

    fn counting_settings(&self, cx: &Context<Self>) -> SettingsSection {
        let now = self.hits.preferences;
        let apart = "Hits this close together are one";
        let choices = [0, 1, 2, 3, 5].map(|seconds: u64| {
            let mut to = now;
            to.apart_ms = seconds * 1000;
            let label = match seconds {
                0 => "Off",
                1 => "1 second",
                2 => "2 seconds",
                3 => "3 seconds",
                _ => "5 seconds",
            };
            (label, to == now, Action::Hits(HitsAction::Preferences(to)))
        });
        let mut section = SettingsSection::new("Counting");
        let switches: [(_, _, Part); 4] = [
            ("Count hits", "hits.hits", |to| &mut to.hits),
            ("Split when a boss dies", "hits.splits", |to| &mut to.splits),
            ("New game starts an attempt", "hits.new-game", |to| {
                &mut to.new_game
            }),
            ("Show the attached game's run", "hits.follow-game", |to| {
                &mut to.follow_game
            }),
        ];
        for (name, path, part) in switches {
            section = section
                .setting(name, self.hit_switch(name, part, cx))
                .kept(path);
        }
        section
            .setting(
                apart,
                self.setting_choice("hits-apart", apart, choices.into(), cx),
            )
            .kept("hits.apart-ms")
    }

    /// Keys and buttons for a command of our own, which work while the game has
    /// the focus.
    pub(super) fn own_hotkeys(
        &mut self,
        own: &'static Own,
        cx: &mut Context<Self>,
    ) -> SettingsSection {
        use veyveytool_core::desktop_hotkeys::{Desktop as System, is_alone};
        let mut section = SettingsSection::new("Global hotkeys").action(
            self.icon_button(
                "settings-all-hotkeys",
                "open",
                "All global hotkeys",
                Action::SettingsPage(SettingsPage::Hotkeys),
                true,
                cx,
            )
            .small(),
        );
        let entries = &self.hotkeys.config.entries;
        let is_for_desktop = |combo: &str| !combo.is_empty() && !is_alone(combo);
        let has_combos = (entries.iter()).any(|hotkey| is_for_desktop(hotkey.combo.trim()));
        if self.hotkeys.desktop_kind == System::Other && has_combos {
            section = section.action(
                self.icon_button(
                    "settings-copy-hotkeys",
                    "copy",
                    "Copy the commands for your desktop's shortcut settings",
                    Action::CopyHotkeyCommands,
                    true,
                    cx,
                )
                .small(),
            );
        }
        for (form, name) in own.forms {
            let set =
                (self.own_hotkey_index(own.name, form)).map(|at| &self.hotkeys.config.entries[at]);
            let (combo, pad) = set.map_or_else(Default::default, |hotkey| {
                (hotkey.combo.clone(), hotkey.pad.clone())
            });
            let field = |this: &mut Self, what: &str, text: &str, pad: bool| {
                let id = format!("{}-hotkey-{form}-{what}", own.name);
                this.capture_field(id, text, Capture::Own(own.name, form, pad), cx)
            };
            let controls = row()
                .gap_2()
                .flex_wrap()
                .child(field(self, "keys", &combo, false))
                .child(field(self, "pad", &pad, true));
            section = section.setting(*name, controls).kept(HOTKEYS);
        }
        section
    }
}
